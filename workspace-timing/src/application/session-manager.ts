/**
 * Module: SessionManager — 会话生命周期与历史折叠管理器
 * File Path: src/application/session-manager.ts
 * Architecture Role: Application layer session state coordinator and persistence bridge
 * Dependencies & Triggers: domain/TimerEngine, persistence/StorageCoordinator, cache/JournalWriter, RecoveryService, domain/HistoryFolder; driven by TimerOrchestrator and Scheduler
 * Responsibilities: Manage start/stop session lifecycles, coordinate crash recovery and checkpoints, execute history folding into daily buckets, and handle idle pause/resume and midnight transitions
 * Exit Semantics & Design Rationale: Guarantees synchronous flush and journal truncate upon session termination; maintains O(1) today metric readouts and atomic watermark updates.
 * Contract Invariant & Boundary: Lifecycle guarantee: endSession enforces two-phase commit — in-memory buffer commit followed by storage sync before journal truncation; crash invariant: journal replay recovers uncheckpointed deltas on restart without double counting.
 */

import type { TimerEngine, TimerSnapshot } from '../domain/timer-engine';
import {
    type WorkspaceTimingData,
    type ActivityMode,
    DEFAULT_RAW_RETENTION_DAYS,
    DEFAULT_SESSION_CAP,
    MAX_SESSIONS_PER_DAY,
    FOLD_CHECKPOINT_MOD,
} from '../domain/models';
import { TimeAggregator, parseLocalDate } from '../domain/time-aggregator';
import { migrateToFolded } from '../domain/history-folder';
import type { StorageCoordinator } from '../persistence/storage-coordinator';
import type { JournalWriter } from '../cache/journal-writer';
import type { RecoveryService } from './recovery-service';
import { LogLevel, log } from '../integration/logger';

const LOG_STARTING_SESSION = 'SessionManager: starting session';
const LOG_ENDING_SESSION = 'SessionManager: ending session';

/**
 * 契约模型：会话结束落盘计算结果 (SessionResult)
 * 不变量契约：elapsedMs >= 0 且总工时 totalMs 满足单调非递减性。
 */
export interface SessionResult {
    /** 契约时长：本次会话历时 (ms) */
    elapsedMs: number;
    /** 契约时长：累计总时长 (ms) */
    totalMs: number;
    /** 契约计数：历史会话记录总数 */
    sessionCount: number;
}

export class SessionManager {
    private readonly timer: TimerEngine;
    private readonly storage: StorageCoordinator;
    private readonly journal: JournalWriter;
    private readonly recovery: RecoveryService;
    private maxSessions: number;
    /** 原始会话保留窗（天）；0=不折叠 */
    private readonly _rawRetentionDays: number;
    /** checkpoint 计数：折叠按低频节流执行 */
    private _checkpointCount = 0;
    private _sessionActive: boolean = false;

    constructor(
        timer: TimerEngine,
        storage: StorageCoordinator,
        journal: JournalWriter,
        recovery: RecoveryService,
        maxSessions: number = DEFAULT_SESSION_CAP,
        historyRawRetentionDays: number = DEFAULT_RAW_RETENTION_DAYS,
    ) {
        this.timer = timer;
        this.storage = storage;
        this.journal = journal;
        this.recovery = recovery;
        this.maxSessions = maxSessions;
        this._rawRetentionDays = historyRawRetentionDays;
    }

    /** 运行期热更新会话历史上限（0 = 不限） */
    get maxSessionsLimit(): number {
        return this.maxSessions;
    }

    /** 原始会话保留窗（供 orchestrator 迁移/还原路径复用同一参数） */
    get rawRetentionDays(): number {
        return this._rawRetentionDays;
    }

    /**
     * 自动回收与折叠：
     * 1. 跨周归零（旧周全条目沉淀入 dailyTotals）；
     * 2. 单日上限截断（每日最高 20 条，淘汰最远条目入 dailyTotals）；
     * 3. 双阈值折叠过期与溢出容量的会话进 dailyTotals 沉淀层（无损回收、幂等）。
     */
    foldIfNeeded(): void {
        const data = this.timer.data;
        const foldResult = migrateToFolded(
            {
                sessions: data.sessions,
                idleSessions: data.idleSessions,
                dailyTotals: data.dailyTotals,
            },
            {
                retentionDays: this._rawRetentionDays,
                maxSessions: this.maxSessions,
                maxPerDay: MAX_SESSIONS_PER_DAY,
                pruneWeekly: true,
            },
        );
        if (foldResult.foldedSessionCount === 0 && foldResult.foldedIdleCount === 0) return;
        this.timer.replaceData({
            ...data,
            sessions: foldResult.sessions,
            idleSessions: foldResult.idleSessions,
            dailyTotals: foldResult.dailyTotals,
        });
        log(
            LogLevel.Info,
            `SessionManager: folded ${foldResult.foldedSessionCount} session(s) and ` +
                `${foldResult.foldedIdleCount} idle session(s) into ` +
                `${Object.keys(foldResult.dailyTotals).length} daily bucket(s)`,
        );
    }

    /**
     * 显式触发会话生命周期自动回收。
     */
    autoRecycleSessions(): void {
        this.foldIfNeeded();
    }

    /** 是否处于活跃会话中 */
    get isSessionActive(): boolean {
        return this._sessionActive;
    }

    /**
     * 运行期热更新会话历史保留条数上限（0 = 不限）。
     */
    setMaxSessions(maxSessions: number): void {
        this.maxSessions = maxSessions;
        this.foldIfNeeded();
    }

    /** 获取计时器快照 */
    get snapshot(): TimerSnapshot {
        return this.timer.snapshot();
    }

    /**
     * 生命周期契约：执行崩溃恢复流程并开启当前工作区新会话。
     * 设计依据：先回放 Journal 未入库切片，再原子注入 TimerEngine 内存态，保证重启不丢时间。
     * @returns 恢复并启动后的工作区最新计时数据快照
     */
    async startSession(): Promise<WorkspaceTimingData> {
        log(LogLevel.Info, LOG_STARTING_SESSION);

        // 1. 崩溃恢复
        const data = await this.recovery.recover(this._rawRetentionDays, this.maxSessions);

        // 2. 替换计时器数据
        this.timer.replaceData(data);

        // 3. 开始计时
        this.timer.start();
        this._sessionActive = true;

        log(LogLevel.Info, `SessionManager: session started, base totalMs=${data.totalMs}`);
        return data;
    }

    /**
     * 生命周期契约：正常终止当前会话并执行全量持久化。
     * 崩溃安全保证：执行两阶段落盘（flushAll 缓存 -> 全量落盘 JSON -> 原子清空 Journal），不变量：落盘成功前绝不截断 Journal。
     * @returns 会话终止计算结果
     */
    async endSession(): Promise<SessionResult> {
        if (!this._sessionActive) {
            return { elapsedMs: 0, totalMs: this.timer.data.totalMs, sessionCount: 0 };
        }

        log(LogLevel.Info, LOG_ENDING_SESSION);

        // 1. 强制 flush 所有缓存数据到 journal
        const flushedCount = await this.journal.flushAll();
        if (flushedCount > 0) {
            log(LogLevel.Debug, `SessionManager: flushed ${flushedCount} slices before stop`);
        }

        // 2. 停止计时器
        const elapsed = this.timer.stop();
        this._sessionActive = false;

        // 3. 自动折叠
        this.foldIfNeeded();

        // 4. 全量存盘（会话结束属关键事件，强制 JSON 备份）
        // 关键时序防护：落盘持久化时必须携带有效时间戳作为安全水位线。
        // 若在 save 之后、truncate 之前遭遇异常崩溃/断电，下次启动恢复时此水位线能杜绝未截断的 journal 切片被二次回放累加。
        const endWatermark = this.timer.data.lastSavedAtMs || Date.now();
        const finalData: WorkspaceTimingData = {
            ...this.timer.data,
            sessions: [...this.timer.data.sessions],
            metadata: { ...this.timer.data.metadata, lastJournalTs: endWatermark },
        };
        await this.storage.save(finalData, true);

        // 5. 清空 journal（await 确保退出路径上 truncate 落盘）
        await this.journal.truncate();

        // 6. 截断成功后原子复位内存水位线
        this.timer.replaceData({
            ...this.timer.data,
            sessions: [...this.timer.data.sessions],
            metadata: { ...this.timer.data.metadata, lastJournalTs: 0 },
        });

        const foldedCount = Object.values(this.timer.data.dailyTotals ?? {}).reduce(
            (sum, b) => sum + (b.sessionCount || 0),
            0,
        );
        const result: SessionResult = {
            elapsedMs: elapsed,
            totalMs: this.timer.data.totalMs,
            sessionCount: foldedCount + this.timer.data.sessions.length,
        };

        log(
            LogLevel.Info,
            `SessionManager: session ended, elapsed=${elapsed}ms, total=${this.timer.data.totalMs}ms`,
        );
        return result;
    }

    /**
     * 获取今日累计时长 (ms)——O(1)：直接读 TimerEngine 增量计数器
     */
    getTodayMs(): number {
        return this.timer.getTodayMs();
    }

    /**
     * 获取今日全量工时指标快照（单次由 TimerEngine 统一计算，避免心跳重复开销）
     */
    getTodayMetrics(now: number = Date.now()): {
        todayMs: number;
        todayManualMs: number;
        todayAiMs: number;
        todayIdleMs: number;
    } {
        return this.timer.getTodayMetrics(now);
    }

    /**
     * 持久化当前状态快照至三级存储协调器
     */
    private async persistSnapshot(lastSavedAtMs: number = Date.now()): Promise<void> {
        const snap = this.timer.snapshot();
        const data: WorkspaceTimingData = {
            ...this.timer.data,
            totalMs: snap.totalMs,
            lastSavedAtMs,
            sessions: [...this.timer.data.sessions],
        };
        await this.storage.save(data);
    }

    /**
     * 仅保存当前状态（不结束会话）
     * 由 Scheduler 周期性调用。
     */
    async saveCheckpoint(): Promise<void> {
        if (
            (this.maxSessions > 0 && this.timer.data.sessions.length > this.maxSessions) ||
            ++this._checkpointCount % FOLD_CHECKPOINT_MOD === 0
        ) {
            this.foldIfNeeded();
        }

        await this.persistSnapshot();
        log(LogLevel.Debug, `SessionManager: checkpoint saved, totalMs=${this.timer.data.totalMs}`);
    }

    /**
     * 跨午夜自然日会话切分与轮转
     */
    async rotateSessionAtMidnight(): Promise<void> {
        if (!this._sessionActive) return;

        const today = TimeAggregator.todayStr();
        const todayZeroMs = parseLocalDate(today);

        log(LogLevel.Info, `SessionManager: rotating session at midnight (${today})`);
        this.timer.rotateSession(todayZeroMs);
        this.foldIfNeeded();

        this.advanceJournalWatermark(todayZeroMs);
        await this.persistSnapshot();
    }

    /**
     * 系统休眠/挂起恢复处理
     */
    async handleSystemResume(sleepStartMs: number, resumeMs: number): Promise<void> {
        if (!this._sessionActive) return;

        log(LogLevel.Info, `SessionManager: handling system resume (gap=${resumeMs - sleepStartMs}ms)`);
        this.timer.resumeFromSleep(sleepStartMs, resumeMs);
        this.foldIfNeeded();

        this.advanceJournalWatermark(resumeMs);
        await this.persistSnapshot(resumeMs);
    }

    /**
     * 推进 journal 回放水位线（数值类型安全）
     */
    private advanceJournalWatermark(boundaryMs: number): void {
        this.timer.replaceData({
            ...this.timer.data,
            sessions: [...this.timer.data.sessions],
            metadata: { ...this.timer.data.metadata, lastJournalTs: boundaryMs },
        });
    }

    /** 是否正处于空闲离开暂停态 */
    get isPausedIdle(): boolean {
        return this.timer.isPausedIdle;
    }

    /** 当前活动模式 */
    get currentMode(): ActivityMode {
        return this.timer.currentMode;
    }

    /** 切换活动模式 */
    switchMode(mode: ActivityMode): void {
        if (this.timer.currentMode === mode) return;
        this.timer.switchMode(mode);
        log(LogLevel.Debug, `SessionManager: activity mode switched to ${mode}`);
    }

    /**
     * 处理空闲超时自动暂停：追溯截断至离开时刻
     */
    async handleIdlePause(idleStartMs: number): Promise<void> {
        if (!this._sessionActive) return;
        log(LogLevel.Info, `SessionManager: handling idle pause (retroactive to ${idleStartMs})`);

        this.timer.pauseForIdle(idleStartMs);
        this.foldIfNeeded();
        this.advanceJournalWatermark(idleStartMs);

        await this.saveCheckpoint();
        await this.journal.truncate();
    }

    /**
     * 处理空闲唤醒恢复
     */
    async handleIdleResume(resumeMs: number, idleStartMs: number = 0): Promise<void> {
        if (!this._sessionActive) return;
        log(LogLevel.Info, `SessionManager: handling idle resume (at ${resumeMs})`);

        this.timer.resumeFromIdle(resumeMs, idleStartMs);
        this.advanceJournalWatermark(resumeMs);
        await this.saveCheckpoint();
    }

    /**
     * 处理 Agent 突发大规模操作：对进行中会话或空闲超时进行有界追溯纠偏与空闲复活
     */
    async handleAgentBurst(
        burstTimeMs?: number,
        maxLookbackMs?: number,
    ): Promise<{ reclassifiedMs: number; revivedIdleMs: number }> {
        if (!this._sessionActive) {
            return { reclassifiedMs: 0, revivedIdleMs: 0 };
        }
        const result = this.timer.reclassifyOrReviveToAi(burstTimeMs, maxLookbackMs);
        if (result.reclassifiedMs > 0 || result.revivedIdleMs > 0) {
            log(
                LogLevel.Info,
                `SessionManager: Agent burst applied (reclassified=${result.reclassifiedMs}ms, revivedIdle=${result.revivedIdleMs}ms)`,
            );
            this.foldIfNeeded();
            const now = burstTimeMs ?? Date.now();
            this.advanceJournalWatermark(now);
            await this.saveCheckpoint();
        }
        return result;
    }

    /** 获取今日手动工时 */
    getTodayManualMs(): number {
        return this.timer.getTodayManualMs();
    }

    /** 获取今日 AI 工时 */
    getTodayAiMs(): number {
        return this.timer.getTodayAiMs();
    }

    /** 获取今日空闲离开工时 */
    getTodayIdleMs(): number {
        return this.timer.getTodayIdleMs();
    }
}
