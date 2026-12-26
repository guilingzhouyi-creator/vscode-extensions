/**
 * Module: StatusBarController — VS Code 状态栏计时渲染控制器
 * File Path: src/presentation/status-bar-controller.ts
 * Architecture Role: Presentation layer status bar widget and accessibility manager
 * Dependencies & Triggers: vscode API, domain/models.ts, domain/TimeAggregator.ts, i18n subsystem; triggered by Scheduler tick and command palette
 * Responsibilities: Render real-time today/total durations across 3 display modes; display dynamic activity icons (manual watch, AI sparkle, idle pause); manage a11y labels and tooltips; debounce UI re-renders
 * Exit Semantics & Design Rationale: Compares against cached _lastText to prevent high-frequency DOM jitter and CPU thrashing; guarantees proper resource disposal on extension shutdown
 */

import {
    window,
    StatusBarAlignment,
    type StatusBarItem,
} from 'vscode';
import {
    type StatusBarMode,
    STATUS_BAR_PRIORITY,
    TIMING_COMMAND_IDS,
    STATUS_BAR_MODE_TODAY_TOTAL,
    STATUS_BAR_MODE_TOTAL_TODAY,
    STATUS_BAR_MODE_COMPACT,
    STATE_PAUSED_IDLE,
    ACTIVITY_MODE_MANUAL,
    ACTIVITY_MODE_AI,
} from '../domain/models';
import { TimeAggregator } from '../domain/time-aggregator';
import { LogLevel, log } from '../integration/logger';
import { t, format } from '../i18n/index';

export type { StatusBarMode };

const KEY_MODE_TODAY_TOTAL = 'statusBar.mode.today-total';
const KEY_MODE_TOTAL_TODAY = 'statusBar.mode.total-today';
const KEY_MODE_COMPACT = 'statusBar.mode.compact';

const A11Y_ROLE_BUTTON = 'button';
const ICON_WATCH = '$(watch)';
const ICON_DEBUG_PAUSE = '$(debug-pause)';
const ICON_SPARKLE = '$(sparkle)';

/** 模式名 i18n key（命令提示与 tooltip 共用，杜绝硬编码中文双轨） */
const MODE_LABEL_KEYS: Record<StatusBarMode, typeof KEY_MODE_TODAY_TOTAL | typeof KEY_MODE_TOTAL_TODAY | typeof KEY_MODE_COMPACT> = {
    [STATUS_BAR_MODE_TODAY_TOTAL]: KEY_MODE_TODAY_TOTAL,
    [STATUS_BAR_MODE_TOTAL_TODAY]: KEY_MODE_TOTAL_TODAY,
    [STATUS_BAR_MODE_COMPACT]: KEY_MODE_COMPACT,
};

/** 获取模式显示名（本地化） */
export function statusBarModeLabel(mode: StatusBarMode): string {
    return t()[MODE_LABEL_KEYS[mode]];
}

const MODE_CYCLE: readonly StatusBarMode[] = [
    STATUS_BAR_MODE_TODAY_TOTAL,
    STATUS_BAR_MODE_TOTAL_TODAY,
    STATUS_BAR_MODE_COMPACT,
];

export interface StatusBarConfig {
    enabled?: boolean;
    /** 显示模式（workspaceTiming.statusBar.mode 初始值；点击状态栏循环切换后由调用方持久化） */
    mode?: StatusBarMode;
}

export class StatusBarController {
    private readonly statusBarItem: StatusBarItem;
    private _enabled: boolean = true;
    private _mode: StatusBarMode = STATUS_BAR_MODE_TODAY_TOTAL;
    private _todayMs: number = 0;
    private _totalMs: number = 0;
    /** 上次渲染的文本（变更检测，避免每秒无谓重绘） */
    private _lastText: string = '';
    private _lastA11yLabel: string = '';
    private _visible: boolean = false;

    private _todayManualMs: number = 0;
    private _todayAiMs: number = 0;
    private _todayIdleMs: number = 0;
    private _activityMode: string = ACTIVITY_MODE_MANUAL;
    private _lastModeForTooltip: StatusBarMode | null = null;
    private _lastActivityModeForTooltip: string | null = null;

    constructor() {
        this.statusBarItem = window.createStatusBarItem(
            StatusBarAlignment.Right,
            STATUS_BAR_PRIORITY,
        );
        this.statusBarItem.name = t()['panel.title'];
        this.statusBarItem.command = TIMING_COMMAND_IDS.SHOW_STATUS;
        this.updateTooltipAndA11y('');
    }

    /** 更新配置（显示开关 / 显示模式；由 ConfigWatcher 配置热应用与命令循环切换共用） */
    updateConfig(config: Partial<StatusBarConfig>): void {
        if (config.enabled !== undefined) this._enabled = config.enabled;
        if (config.mode !== undefined && config.mode !== this._mode) this._mode = config.mode;
        this.refresh();
    }

    /** 更新计时数据并刷新显示 */
    updateTime(
        todayMs: number,
        totalMs: number,
        extra?: {
            todayManualMs?: number;
            todayAiMs?: number;
            todayIdleMs?: number;
            activityMode?: string;
        },
    ): void {
        this._todayMs = todayMs;
        this._totalMs = totalMs;
        if (extra?.todayManualMs !== undefined) this._todayManualMs = extra.todayManualMs;
        if (extra?.todayAiMs !== undefined) this._todayAiMs = extra.todayAiMs;
        if (extra?.todayIdleMs !== undefined) this._todayIdleMs = extra.todayIdleMs;
        if (extra?.activityMode !== undefined) this._activityMode = extra.activityMode;
        this.refresh();
    }

    /** 同步更新 Tooltip、Name 与无障碍信息，确保语言热切换与模式切换即时生效 */
    private updateTooltipAndA11y(rawText: string): void {
        if (this._lastModeForTooltip !== this._mode || this._lastActivityModeForTooltip !== this._activityMode) {
            this._lastModeForTooltip = this._mode;
            this._lastActivityModeForTooltip = this._activityMode;

            let activityLabel = '';
            if (this._activityMode === STATE_PAUSED_IDLE) {
                activityLabel = t()['statusBar.idle'];
            } else if (this._activityMode === ACTIVITY_MODE_AI) {
                activityLabel = t()['statusBar.ai'];
            }

            const nextTooltip = activityLabel
                ? format(
                    t()['statusBar.tooltipWithActivity'],
                    t()['statusBar.tooltip'],
                    statusBarModeLabel(this._mode),
                    activityLabel,
                )
                : format(
                    t()['statusBar.tooltipWithMode'],
                    t()['statusBar.tooltip'],
                    statusBarModeLabel(this._mode),
                );

            this.statusBarItem.tooltip = nextTooltip;
        }

        const title = t()['panel.title'];
        if (this.statusBarItem.name !== title) {
            this.statusBarItem.name = title;
        }

        const a11yLabel = rawText ? `${title}: ${rawText}` : title;
        if (this._lastA11yLabel !== a11yLabel) {
            this._lastA11yLabel = a11yLabel;
            this.statusBarItem.accessibilityInformation = {
                label: a11yLabel,
                role: A11Y_ROLE_BUTTON,
            };
        }
    }

    /** 刷新状态栏显示 */
    private refresh(): void {
        if (!this._enabled) {
            if (this._visible) {
                this.statusBarItem.hide();
                this._visible = false;
                this._lastText = '';
            }
            return;
        }

        let text: string;
        switch (this._mode) {
            case STATUS_BAR_MODE_TODAY_TOTAL:
                text = format(t()['statusBar.todayTotal'],
                    TimeAggregator.formatDurationCompact(this._todayMs),
                    TimeAggregator.formatDurationCompact(this._totalMs));
                break;
            case STATUS_BAR_MODE_TOTAL_TODAY:
                text = format(t()['statusBar.totalToday'],
                    TimeAggregator.formatDurationCompact(this._totalMs),
                    TimeAggregator.formatDurationCompact(this._todayMs));
                break;
            case STATUS_BAR_MODE_COMPACT:
                text = TimeAggregator.formatDurationCompact(this._todayMs);
                break;
        }

        let icon = ICON_WATCH;
        if (this._activityMode === STATE_PAUSED_IDLE) {
            icon = ICON_DEBUG_PAUSE;
        } else if (this._activityMode === ACTIVITY_MODE_AI) {
            icon = ICON_SPARKLE;
        }

        const displayText = `${icon} ${text}`;

        // 仅在文本实际变化时更新，避免每秒触发 VS Code 状态栏重绘
        if (displayText !== this._lastText) {
            this.statusBarItem.text = displayText;
            this._lastText = displayText;
        }

        // 同步更新 tooltip、name 与无障碍信息（热切换语言或模式切换时确保即时生效）
        this.updateTooltipAndA11y(text);

        // 仅在首次或从隐藏恢复时调用 .show()，避免冗余重排
        if (!this._visible) {
            this.statusBarItem.show();
            this._visible = true;
        }
    }

    /** 循环切换显示模式 */
    cycleMode(): StatusBarMode {
        const idx = MODE_CYCLE.indexOf(this._mode);
        this._mode = MODE_CYCLE[(idx + 1) % MODE_CYCLE.length];
        this.refresh();
        log(LogLevel.Debug, `StatusBarController: mode switched to ${this._mode}`);
        return this._mode;
    }

    /** 初始化并激活状态栏显示 */
    show(): void {
        this._enabled = true;
        this.refresh();
    }

    /** 隐藏状态栏 */
    hide(): void {
        if (this._visible) {
            this.statusBarItem.hide();
            this._visible = false;
            this._lastText = '';
        }
    }

    /** 获取当前模式 */
    get mode(): StatusBarMode {
        return this._mode;
    }

    /** 释放资源并清除显示状态 */
    dispose(): void {
        this.hide();
        this.statusBarItem.dispose();
    }
}
