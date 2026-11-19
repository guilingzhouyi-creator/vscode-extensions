/**
 * Module: ExtensionEntry — VS Code 扩展生命周期入口与组合根
 * File Path: src/extension.ts
 * Architecture Role: Composition root for VS Code extension lifecycle, dependency wiring, and runtime activation/deactivation
 * Dependencies & Triggers: VS Code extension runtime events (onStartupFinished); wires Domain, Cache, Persistence, Application, Presentation, and Integration layers
 * Responsibilities: Initialize logging and i18n subsystem; assemble storage coordinator and cache pipelines; construct orchestrator, status bar, and command registrars; manage workspace activation and graceful deactivation teardown
 * Exit Semantics & Design Rationale: Follows strict bottom-up bootstrap (Logger -> Storage -> Cache -> Domain -> Application -> Presentation); ensures zero data loss on deactivation via orchestrator.stop() synchronous flushing and subscription disposal
 */

import {
    window,
    workspace,
    env,
    ExtensionMode,
    type ExtensionContext,
} from 'vscode';

// Domain
import { TimerEngine } from './domain/timer-engine';
import { LogLevel, setLogLevel, log, addLogSink } from './integration/logger';

// Cache
import { JournalWriter } from './cache/journal-writer';

// Persistence
import { WorkspaceStateProvider } from './persistence/workspace-state-provider';
import { FileStorageProvider } from './persistence/file-storage-provider';
import { JournalStorageProvider } from './persistence/journal-storage-provider';
import { StorageCoordinator } from './persistence/storage-coordinator';

// Application
import { TimerOrchestrator } from './application/timer-orchestrator';
import { SessionManager } from './application/session-manager';
import { DisableManager } from './application/disable-manager';
import { Scheduler } from './application/scheduler';
import { RecoveryService } from './application/recovery-service';

// Presentation
import { StatusBarController } from './presentation/status-bar-controller';
import { CommandRegistrar } from './presentation/command-registrar';
import { DashboardPanel } from './presentation/dashboard-panel';
import { GlobalStorageProvider } from './persistence/global-storage-provider';
import { GlobalAggregator } from './application/global-aggregator';
import { TimeBasedCacheStrategy } from './cache/i-cache-strategy';
import { normalizeWorkspaceId } from './domain/global-types';
import {
    createDashboardMessageHandler,
    type MessageRouterContext,
} from './presentation/dashboard-messages';
import { init as initI18n } from './i18n/index';

// Integration
import { ConfigWatcher, readTimingConfig } from './integration/config-watcher';
import { ActivityWatcher } from './integration/activity-watcher';

const LOG_ACTIVATING = 'WorkspaceTiming: activating...';
const LOG_NO_WORKSPACE = 'WorkspaceTiming: no workspace folder, running in degraded mode';
const LOG_ACTIVATION_FAILED = 'WorkspaceTiming: activation failed';
const LOG_DEACTIVATING = 'WorkspaceTiming: deactivating...';
const LOG_DEACTIVATION_ERROR = 'WorkspaceTiming: deactivation error';
const LOG_DEACTIVATED = 'WorkspaceTiming: deactivated';

let orchestrator: TimerOrchestrator | null = null;
let statusBar: StatusBarController | null = null;
let commandRegistrar: CommandRegistrar | null = null;
let configWatcher: ConfigWatcher | null = null;
let activityWatcher: ActivityWatcher | null = null;
let scheduler: Scheduler | null = null;
// 全局聚合器提升到模块级：命令注册（clearGlobal）需要在 activate 作用域之外访问。
let globalAggregatorRef: GlobalAggregator | null = null;

/** 面板消息路由依赖（延迟解引用模块级变量，兼容无工作区降级模式） */
function getRouterContext(): MessageRouterContext {
    return {
        getOrchestrator: () => orchestrator,
        getStatusBar: () => statusBar,
        getDashboard: () => DashboardPanel.currentPanel ?? null,
    };
}

/** 面板数据异步刷新（具名函数，避免在 tick 监听中形成深度内联回调） */
async function updateDashboardIfVisible(targetOrchestrator: TimerOrchestrator): Promise<void> {
    try {
        const data = await targetOrchestrator.getDashboardData();
        DashboardPanel.currentPanel?.updateData(data);
    } catch (err) {
        // 面板更新失败不应导致扩展主机崩溃（未处理的 Promise 拒绝）
        log(LogLevel.Warn, 'Dashboard update failed', err as Error);
    }
}

export function activate(context: ExtensionContext): void {
    const startTime = Date.now();

    // 初始化 i18n（先按 VS Code 语言；进入完整模式后按用户 locale 配置覆盖）
    initI18n(undefined, env.language);

    // 设置日志等级
    setLogLevel(context.extensionMode === ExtensionMode.Development
        ? LogLevel.Debug
        : LogLevel.Info);

    // 建立 VS Code 原生 OutputChannel 并挂载为双轨日志汇流接收器
    const outputChannel = window.createOutputChannel('Workspace Timing');
    context.subscriptions.push(outputChannel);
    const unsubscribeSink = addLogSink((entry) => {
        const errorDetail = entry.detail ? `\n${entry.detail}` : '';
        outputChannel.appendLine(`${entry.prefix} ${entry.message}${errorDetail}`);
    });
    context.subscriptions.push({ dispose: unsubscribeSink });

    log(LogLevel.Info, LOG_ACTIVATING);

    try {
        // ─── 获取工作区根目录 ───
        const workspaceRoot = workspace.workspaceFolders?.[0]?.uri;

        if (workspaceRoot) {
            // ═══ 有工作区：完整模式（计时 + 存储 + 状态栏）═══
            const timer = new TimerEngine();

            // 读取用户配置（复用 ConfigWatcher 的 readTimingConfig，保证初始化/运行期配置同源）
            const cfg = readTimingConfig();
            // 按配置覆盖语言（auto=跟随 VS Code 显示语言）
            initI18n(cfg.locale, env.language);

            // Persistence 层
            const workspaceStateProvider = new WorkspaceStateProvider(context);
            const fileStorageProvider = new FileStorageProvider(workspaceRoot);
            const journalStorageProvider = new JournalStorageProvider(workspaceRoot);
            const storage = new StorageCoordinator(
                workspaceStateProvider,
                fileStorageProvider,
                journalStorageProvider,
            );
            // 缓存层：根据用户配置注入环形缓冲区容量与基于时间的刷盘策略
            const journal = new JournalWriter(
                journalStorageProvider,
                cfg.ringBufferCapacity,
                new TimeBasedCacheStrategy(cfg.journalFlushIntervalMs),
            );

            // Application 层
            const disableManager = new DisableManager(cfg);
            // 崩溃恢复编排（应用层）经端口注入存储与 journal，持久化层只留原始读写原语
            const recovery = new RecoveryService(storage, journalStorageProvider);
            const sessionManager = new SessionManager(timer, storage, journal, recovery, cfg.maxSessions, cfg.historyRawRetentionDays);
            scheduler = new Scheduler(journal, sessionManager, {
                journalFlushIntervalMs: cfg.journalFlushIntervalMs,
                fullSaveIntervalMs: cfg.fullSaveIntervalMs,
                journalEnabled: cfg.journalEnabled ?? true,
            });
            const globalStorage = new GlobalStorageProvider(context);
            // 工作区信息经解析器注入（依赖倒置）：GlobalAggregator 不再直连 vscode API
            const globalAggregator = new GlobalAggregator(globalStorage, () => {
                const root = workspace.workspaceFolders?.[0];
                if (!root) return undefined;
                return {
                    id: normalizeWorkspaceId(root.uri.toString()),
                    name: root.name,
                    uri: root.uri.toString(),
                };
            });
            globalAggregatorRef = globalAggregator;
            orchestrator = new TimerOrchestrator(
                timer, storage, journal, sessionManager, disableManager, scheduler, globalAggregator,
            );

            // Presentation 层
            statusBar = new StatusBarController();
            statusBar.show();

            // 状态栏 + 面板 tick（今日 + 累计 + 双轨与空闲）
            // 面板数据刷新节流：状态栏每秒更新，但 getDashboardData() 含全量 sessions 聚合（O(N)），
            // 面板不可见/无面板时跳过，且每秒刷新会造成 CPU/内存压力。面板数据降为每 5 秒刷新。
            let lastPanelUpdateMs = 0;
            const PANEL_REFRESH_INTERVAL_MS = 5000;
            orchestrator.onTick((tickData) => {
                statusBar?.updateTime(tickData.todayMs, tickData.totalMs, tickData);
                const now = Date.now();
                // 面板必须存在且可见才聚合：隐藏面板的 updateData 本就空转，聚合纯属浪费
                if (DashboardPanel.currentPanel?.isVisible && orchestrator
                    && now - lastPanelUpdateMs >= PANEL_REFRESH_INTERVAL_MS) {
                    lastPanelUpdateMs = now;
                    void updateDashboardIfVisible(orchestrator);
                }
            });
            orchestrator.onStateChange((state) => {
                if (state === 'disabled') {
                    statusBar?.updateTime(0, 0);
                }
            });
            orchestrator.onWeeklyLimitExceeded((msg) => {
                void window.showWarningMessage(msg);
            });

            // Dashboard 面板消息路由（分发逻辑见 presentation/dashboardMessages.ts）
            DashboardPanel.setMessageHandler(createDashboardMessageHandler(getRouterContext()));

            // Integration 层：活动监听（编辑器交互、外部文件系统与 Git 变动检测）
            activityWatcher = new ActivityWatcher(
                {
                    idleTimeoutMinutes: cfg.idleTimeoutMinutes,
                    aiDetectionEnabled: cfg.aiDetectionEnabled,
                    aiCooldownSeconds: cfg.aiCooldownSeconds,
                },
                {
                    onActivity: (mode, ts) => {
                        void orchestrator?.handleActivity(mode, ts);
                    },
                    onIdle: (ts) => {
                        void orchestrator?.handleIdleTimeout(ts);
                    },
                    onModeChange: (mode) => {
                        if (mode !== 'idle') {
                            orchestrator?.handleModeChange(mode);
                        }
                    },
                    onAgentBurst: (ts, fileCount) => {
                        void orchestrator?.handleAgentBurst(ts, fileCount);
                    },
                },
            );
            activityWatcher.start();

            // Integration 层（配置变更监听；语言热切换时按新语言重建面板）
            configWatcher = new ConfigWatcher(
                orchestrator,
                statusBar,
                () => DashboardPanel.recreateForLocale(),
                activityWatcher,
            );
            configWatcher.start();

            // 启动计时
            orchestrator.start();

            log(LogLevel.Info,
                `WorkspaceTiming: full mode activated (${Date.now() - startTime}ms)`);

        } else {
            // ═══ 无工作区：降级模式（仅注册命令）═══
            log(LogLevel.Info, LOG_NO_WORKSPACE);
        }

        // ─── 无论有无工作区，命令必须注册 ───
        commandRegistrar = new CommandRegistrar();
        // 注册全局与工作区级命令：注入 orchestrator、statusBar、globalAggregatorRef 与 activityWatcher 支持模式切换与全局数据重置
        commandRegistrar.register(context, orchestrator, statusBar, globalAggregatorRef, activityWatcher);

        const elapsed = Date.now() - startTime;
        log(LogLevel.Info, `WorkspaceTiming: activated in ${elapsed}ms`);

    } catch (err) {
        log(LogLevel.Error, LOG_ACTIVATION_FAILED, err as Error);
    }
}

export async function deactivate(): Promise<void> {
    log(LogLevel.Info, LOG_DEACTIVATING);

    try {
        // 停止活动监听
        activityWatcher?.dispose();

        // 停止配置监听
        configWatcher?.stop();

        // 停止调度器（同步清理定时器）
        scheduler?.stop();

        // 停止计时并存盘（await 确保数据完整落盘，避免扩展卸载时丢数据）
        if (orchestrator) {
            await orchestrator.stop();
        }

        // 释放命令
        commandRegistrar?.dispose();

        // 释放状态栏
        statusBar?.dispose();

        // 关闭 Dashboard 面板并清除全局消息处理器（释放闭包引用，防泄漏）
        DashboardPanel.disposeCurrent();
        DashboardPanel.setMessageHandler(null);

    } catch (err) {
        log(LogLevel.Error, LOG_DEACTIVATION_ERROR, err as Error);
    }

    log(LogLevel.Info, LOG_DEACTIVATED);
}
