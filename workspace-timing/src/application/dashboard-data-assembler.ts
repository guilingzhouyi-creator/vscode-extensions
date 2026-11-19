/**
 * Module: DashboardDataAssembler — 面板数据传输对象组装器
 * File Path: src/application/dashboard-data-assembler.ts
 * Architecture Role: Application layer pure projection engine and view model assembler
 * Dependencies & Triggers: domain/models.ts, domain/TimeAggregator.ts, domain/dashboard-types.ts, GlobalAggregator; invoked by TimerOrchestrator and exporters
 * Responsibilities: Assemble ReadonlyTimingData, configuration options, and GlobalSnapshot into unified DashboardData; project 7-day stats, heatmaps, and weekly trends
 * Exit Semantics & Design Rationale: Pure deterministic function without I/O or mutable state; ensures mathematical consistency across webview UI and export subsystems
 */

import {
    TimingConfig,
    ReadonlyTimingData,
    DailyTotalsMap,
    TimeSession,
    DEFAULT_RING_BUFFER_CAP,
    DEFAULT_JOURNAL_FLUSH_MS,
    MS_PER_MINUTE,
    DEFAULT_MAX_SESSIONS,
    DEFAULT_WEEKLY_LIMIT_HOURS,
    DEFAULT_RAW_RETENTION_DAYS,
} from '../domain/models';
import { TimeAggregator, type WeeklySummary } from '../domain/time-aggregator';
import type { DashboardData, DailyDetail, WeeklyTrendEntry } from '../domain/dashboard-types';
import { DEFAULT_HEATMAP_WEEKS, DEFAULT_TREND_WEEKS, ISO_DATE_MD_START } from '../domain/constants-chart';
import { currentLocale } from '../i18n/index';
import type { GlobalSnapshot } from './global-aggregator';

/** 入参聚合上下文：隔离外部对象直接传入，显式声明依赖字段 */
export interface AssembleContext {
    data: ReadonlyTimingData;
    currentTotalMs: number;
    todayMs: number;
    manualTodayMs?: number;
    aiTodayMs?: number;
    idleTodayMs?: number;
    manualTotalMs?: number;
    aiTotalMs?: number;
    idleTotalMs?: number;
    config: TimingConfig;
    global: GlobalSnapshot;
}

/**
 * 组装近 N 周趋势列表（纯函数，无 I/O）。
 * 从 TimeAggregator.weeklyTrend 获取原始周统计，映射为带紧凑日期范围 label 的 DTO：
 * label 取 "MM-DD ~ MM-DD" 紧凑区间。
 */
export function buildWeeklyTrendEntries(
    sessions: readonly TimeSession[],
    weeks: number,
    currentSessionStartMs: number,
    dailyTotals?: DailyTotalsMap,
): WeeklyTrendEntry[] {
    return TimeAggregator.weeklyTrend(sessions, weeks, currentSessionStartMs, dailyTotals).map((w) => ({
        weekStart: w.weekStart,
        weekEnd: w.weekEnd,
        label: `${w.weekStart.slice(ISO_DATE_MD_START)} ~ ${w.weekEnd.slice(ISO_DATE_MD_START)}`,
        totalMs: w.totalMs,
        sessionCount: w.sessionCount,
    }));
}

/** 构建今日会话明细（供面板展示；无会话返回 null） */
function buildTodayDetail(data: ReadonlyTimingData): DailyDetail | null {
    const detail = TimeAggregator.dailyDetail(
        data.sessions,
        TimeAggregator.todayStr(),
        data.currentSessionStartMs,
    );
    return detail.sessions.length === 0 ? null : detail;
}

interface ResolvedDashboardConfig {
    readonly isEnabled: boolean;
    readonly globalDisabled: boolean;
    readonly locale: 'auto' | 'zh-CN' | 'en';
    readonly statusBarEnabled: boolean;
    readonly journalEnabled: boolean;
    readonly backupToFile: boolean;
    readonly ringBufferCapacity: number;
    readonly journalFlushIntervalMs: number;
    readonly fullSaveIntervalMs: number;
    readonly maxSessions: number;
    readonly historyRawRetentionDays: number;
    readonly safetySnapshot: boolean;
    readonly weeklyLimitEnabled: boolean;
    readonly weeklyLimitHours: number;
    readonly idleTimeoutMinutes: number;
    readonly aiDetectionEnabled: boolean;
    readonly aiCooldownSeconds: number;
    readonly chartDualTrackDisplay: boolean;
    readonly timeDisplayMode: 'local' | 'utc';
}

const DEFAULT_CONFIG_FALLBACKS: Readonly<{
    locale: 'auto' | 'zh-CN' | 'en';
    journalEnabled: boolean;
    backupToFile: boolean;
    ringBufferCapacity: number;
    journalFlushIntervalMs: number;
    fullSaveIntervalMs: number;
    maxSessions: number;
    historyRawRetentionDays: number;
    safetySnapshot: boolean;
    weeklyLimitEnabled: boolean;
    weeklyLimitHours: number;
    chartDualTrackDisplay: boolean;
    timeDisplayMode: 'local' | 'utc';
}> = Object.freeze({
    locale: 'auto',
    journalEnabled: true,
    backupToFile: true,
    ringBufferCapacity: DEFAULT_RING_BUFFER_CAP,
    journalFlushIntervalMs: DEFAULT_JOURNAL_FLUSH_MS,
    fullSaveIntervalMs: MS_PER_MINUTE,
    maxSessions: DEFAULT_MAX_SESSIONS,
    historyRawRetentionDays: DEFAULT_RAW_RETENTION_DAYS,
    safetySnapshot: true,
    weeklyLimitEnabled: false,
    weeklyLimitHours: DEFAULT_WEEKLY_LIMIT_HOURS,
    chartDualTrackDisplay: true,
    timeDisplayMode: 'local',
});

function applyConfigDefaults(config: TimingConfig): ResolvedDashboardConfig {
    const fallbacks = DEFAULT_CONFIG_FALLBACKS;
    const base: ResolvedDashboardConfig = {
        isEnabled: config.enabled,
        globalDisabled: config.globalDisabled,
        locale: fallbacks.locale,
        statusBarEnabled: config.statusBarEnabled,
        journalEnabled: fallbacks.journalEnabled,
        backupToFile: fallbacks.backupToFile,
        ringBufferCapacity: fallbacks.ringBufferCapacity,
        journalFlushIntervalMs: fallbacks.journalFlushIntervalMs,
        fullSaveIntervalMs: fallbacks.fullSaveIntervalMs,
        maxSessions: fallbacks.maxSessions,
        historyRawRetentionDays: fallbacks.historyRawRetentionDays,
        safetySnapshot: fallbacks.safetySnapshot,
        weeklyLimitEnabled: fallbacks.weeklyLimitEnabled,
        weeklyLimitHours: fallbacks.weeklyLimitHours,
        idleTimeoutMinutes: config.idleTimeoutMinutes,
        aiDetectionEnabled: config.aiDetectionEnabled,
        aiCooldownSeconds: config.aiCooldownSeconds,
        chartDualTrackDisplay: fallbacks.chartDualTrackDisplay,
        timeDisplayMode: fallbacks.timeDisplayMode,
    };

    const keys = Object.keys(fallbacks) as (keyof typeof fallbacks)[];
    for (const key of keys) {
        const val = config[key as keyof TimingConfig];
        if (val !== undefined && val !== null) {
            (base as unknown as Record<string, unknown>)[key] = val;
        }
    }
    return base;
}

/**
 * 组装完整的 DashboardData 视图模型（纯函数，无状态，不触发任何副作用）。
 */
export function buildDashboardData(ctx: AssembleContext): DashboardData {
    const { data, currentTotalMs, todayMs, config, global } = ctx;

    const heatmap = TimeAggregator.heatmapDays(
        data.sessions,
        data.currentSessionStartMs,
        data.dailyTotals,
        DEFAULT_HEATMAP_WEEKS,
    );

    const weeklySummary: WeeklySummary = TimeAggregator.weeklySummary(
        data.sessions,
        data.currentSessionStartMs,
        data.dailyTotals,
    );

    const weeklyTrend = buildWeeklyTrendEntries(
        data.sessions,
        DEFAULT_TREND_WEEKS,
        data.currentSessionStartMs,
        data.dailyTotals,
    );

    const todayDetail = buildTodayDetail(data);

    // 面板会话数与当期有效会话严格对齐（已结束条目 + 进行中会话）
    const effectiveSessions = data.sessions.length + (data.currentSessionStartMs > 0 ? 1 : 0);
    const resolvedConfig = applyConfigDefaults(config);

    return {
        totalMs: currentTotalMs,
        todayMs,
        manualTodayMs: ctx.manualTodayMs,
        aiTodayMs: ctx.aiTodayMs,
        idleTodayMs: ctx.idleTodayMs,
        manualTotalMs: ctx.manualTotalMs,
        aiTotalMs: ctx.aiTotalMs,
        idleTotalMs: ctx.idleTotalMs,
        sessionsCount: effectiveSessions,
        dailyStats: TimeAggregator.last7Days(
            data.sessions,
            data.currentSessionStartMs,
            config.locale === 'en' || config.locale === 'zh-CN' ? config.locale : currentLocale(),
        ),
        heatmap,
        weekTotalMs: weeklySummary.totalMs,
        weeklyTrend,
        weeklySummary,
        todayDetail,
        globalTotalMs: global.totalMs,
        workspaceCount: global.workspaceCount,
        workspaceList: global.workspaces,
        timezone: data.timezone,
        utcOffsetMinutes: data.utcOffsetMinutes,
        ...resolvedConfig,
    };
}
