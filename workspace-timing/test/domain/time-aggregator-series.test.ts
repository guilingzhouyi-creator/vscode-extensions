/**
 * TimeAggregator — 序列、热力图与多周趋势聚合单测
 */
import assert from 'node:assert';
import { loadCompiled } from '../fixtures/fakes';
const { TimeAggregator, parseLocalDate, localDateStr } = loadCompiled('domain/time-aggregator.js');

/** 格式化为本地日期字符串 */
function localDateStrOf(ms) {
    const d = new Date(ms);
    const mm = String(d.getMonth() + 1).padStart(2, '0');
    const dd = String(d.getDate()).padStart(2, '0');
    return `${d.getFullYear()}-${mm}-${dd}`;
}

describe('TimeAggregator：fullDailySeries 双源合并', () => {
    const now = new Date();
    const Y = now.getFullYear(), M = now.getMonth(), D = now.getDate();

    it('折叠桶 + 当期原始计算不重不漏，同日以原始为准', () => {
        // 折叠桶：60 天前（仅桶）+ 昨天（与原始同日，应被覆盖）
        const buckets = {
            [localDateStrOf(new Date(Y, M, D - 60).getTime())]: { totalMs: 60000, sessionCount: 1 },
            [localDateStrOf(new Date(Y, M, D - 1).getTime())]: { totalMs: 999999, sessionCount: 99 },
        };
        // 原始会话：昨天 30 分钟
        const sessions = [{
            startMs: new Date(Y, M, D - 1, 10).getTime(),
            endMs: new Date(Y, M, D - 1, 10, 30).getTime(),
            durationMs: 1800000,
        }];
        const series = TimeAggregator.fullDailySeries(sessions, 0, buckets);
        assert.strictEqual(series.length, 2);
        assert.strictEqual(series[0].date, localDateStrOf(new Date(Y, M, D - 60).getTime()));
        assert.strictEqual(series[0].totalMs, 60000);
        // 按日期查找（不依赖排序位置）
        const byDate = new Map<string, { date: string; totalMs: number }>(series.map(s => [s.date, s]));
        assert.strictEqual(byDate.get(localDateStrOf(new Date(Y, M, D - 1).getTime())).totalMs, 1800000,
            '同日并存时以原始计算覆盖折叠桶');
        // 升序
        for (let i = 1; i < series.length; i++) {
            assert.ok(series[i].date > series[i - 1].date, '应按日期升序');
        }
    });

    it('进行中会话时长并入今日桶', () => {
        // 今天本地零点起（now 必然 >= 零点，区间确定非空）
        const start = new Date(Y, M, D).getTime();
        const series = TimeAggregator.fullDailySeries([], start);
        assert.strictEqual(series.length, 1);
        assert.strictEqual(series[0].date, localDateStrOf(start));
        assert.ok(series[0].totalMs >= 0);
    });
});

// 模拟面板中的 scaleMax 与 dividerPct 核心计算逻辑
function computeTrendScale(trendMsList, limitHours, limitEnabled) {
    const isLimitOn = Boolean(limitEnabled) && typeof limitHours === 'number' && Number.isFinite(limitHours) && limitHours >= 1 && limitHours <= 168;
    const safeLimitHours = isLimitOn ? Math.min(168, Math.max(1, Math.round(limitHours))) : 40;
    const limitMs = isLimitOn ? safeLimitHours * 3600000 : 0;
    const maxTrendMs = Math.max(...trendMsList.map(v => (Number.isFinite(v) && v > 0 ? v : 0)), 0);

    const TARGET_DIVIDER_RATIO = 0.75;
    const scaleMax = isLimitOn
        ? Math.max(limitMs / TARGET_DIVIDER_RATIO, maxTrendMs * 1.15, 1)
        : Math.max(maxTrendMs, 1);

    const dividerPct = isLimitOn ? Math.min(95, Math.max(10, (limitMs / scaleMax) * 100)) : 0;
    const pcts = trendMsList.map(rawMs => Math.min(100, Math.max((rawMs / scaleMax) * 100, rawMs > 0 ? 2 : 0)));

    return { scaleMax, dividerPct, pcts };
}

describe('TimeAggregator：heatmapDays 活动热力图', () => {
    const now = new Date();
    const Y = now.getFullYear(), M = now.getMonth(), D = now.getDate();
    const dow = (now.getDay() + 6) % 7; // 0=周一 … 6=周日

    it('默认生成 24 周 × 7 天网格（全宽活动热力图），首格为周一', () => {
        const days = TimeAggregator.heatmapDays([]);
        assert.strictEqual(days.length, 168, '24 周 × 7 天 = 168 格');
        assert.strictEqual(days[0].weekday, 0, '首格为周一');
    });

    it('生成 12 周 × 7 天网格，首格为窗口起始周一，future 天不计时长', () => {
        const days = TimeAggregator.heatmapDays([], 0, undefined, 12);
        assert.strictEqual(days.length, 84, '12 周 × 7 天 = 84 格');

        // 首格必须是「今日所在周一」往前 11 周的周一（与实现同口径：Date 构造）
        const firstMonday = new Date(Y, M, D - dow - 11 * 7);
        assert.strictEqual(days[0].weekday, 0, '首格为周一');
        assert.strictEqual(days[0].dateStr, localDateStrOf(firstMonday.getTime()));

        // 每列 7 天、周一为首行
        for (let i = 0; i < days.length; i++) {
            assert.strictEqual(days[i].weekday, i % 7, `第 ${i} 格星期错位`);
        }

        // future 天 = 本周尚未到达的天数（周日 dow=6 → 0；周一 dow=0 → 6）
        const futureCount = days.filter(d => d.future).length;
        assert.strictEqual(futureCount, 6 - dow);
        for (const d of days) {
            if (d.future) assert.strictEqual(d.totalMs, 0, 'future 天不计时长');
            else assert.ok(d.totalMs >= 0);
        }
    });

    it('按日聚合：折叠桶 + 原始会话同日以原始为准，档位着色正确', () => {
        const todayStart = new Date(Y, M, D).getTime();
        const yesterdayStart = new Date(Y, M, D - 1).getTime();
        const buckets = {
            [localDateStrOf(yesterdayStart)]: { totalMs: 7200000, sessionCount: 1 }, // 2h → l3
        };
        const sessions = [{
            startMs: yesterdayStart,
            endMs: yesterdayStart + 1800000, // 30m → l1
            durationMs: 1800000,
        }];
        // currentSessionStartMs = 今天零点：验证进行中会话并入今日格
        const days = TimeAggregator.heatmapDays(sessions, todayStart, buckets, 12);
        const byDate = new Map<string, { dateStr: string; totalMs: number; level: number }>(days.map(d => [d.dateStr, d]));
        const yest = byDate.get(localDateStrOf(yesterdayStart));
        assert.ok(yest, '窗口含昨天');
        assert.strictEqual(yest.totalMs, 1800000, '同日原始会话覆盖折叠桶');
        assert.strictEqual(yest.level, 1, '<1h → l1');

        // 进行中会话（今天零点起）并入今日格
        const today = byDate.get(localDateStrOf(todayStart));
        assert.ok(today && today.totalMs > 0, '进行中会话并入今日格');
    });

    it('窗口化：窗口之外的会话不参与聚合（性能边界）', () => {
        // 90 天前（超出 12 周窗口）的会话
        const oldStart = new Date(Y, M, D - 90, 10).getTime();
        const sessions = [{
            startMs: oldStart,
            endMs: oldStart + 3600000,
            durationMs: 3600000,
        }];
        const days = TimeAggregator.heatmapDays(sessions, 0, undefined, 12);
        const total = days.reduce((s, d) => s + d.totalMs, 0);
        assert.strictEqual(total, 0, '窗口外会话不计入');
    });
});

describe('TimeAggregator：last7Days 7天序列', () => {
    const now = new Date();
    const Y = now.getFullYear(), M = now.getMonth(), D = now.getDate();

    it('last7Days：生成按升序排列的 7 天日期序列，支持中英文星期', () => {
        const todayStart = new Date(Y, M, D, 10, 0).getTime();
        const s = [{
            startMs: todayStart,
            endMs: todayStart + 3600000,
            durationMs: 3600000,
        }];

        // 中文（默认）
        const statsZh = TimeAggregator.last7Days(s, 0, 'zh-CN');
        assert.strictEqual(statsZh.length, 7);
        assert.strictEqual(statsZh[6].totalMs, 3600000);
        assert.ok(['日', '一', '二', '三', '四', '五', '六'].includes(statsZh[6].weekday));

        // 英文
        const statsEn = TimeAggregator.last7Days(s, 0, 'en');
        assert.strictEqual(statsEn.length, 7);
        assert.ok(['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'].includes(statsEn[6].weekday));
    });
});

describe('TimeAggregator：weeklySummary 周报跨界与聚合', () => {
    it('weeklySummary：跨周日界跨午夜会话仅计入本周部分，且支持 dailyTotals 折叠层', () => {
        const mondayMs = parseLocalDate(TimeAggregator.weekStartStr(new Date()));
        const mDate = new Date(mondayMs);
        // 上周日 23:00 -> 本周一 02:00（共 3 小时，跨周自然日界）
        const sundayNightStart = new Date(mDate.getFullYear(), mDate.getMonth(), mDate.getDate() - 1, 23, 0).getTime();
        const mondayMorningEnd = new Date(mDate.getFullYear(), mDate.getMonth(), mDate.getDate(), 2, 0).getTime();

        const s = [{
            startMs: sundayNightStart,
            endMs: mondayMorningEnd,
            durationMs: 3 * 3600000,
        }];

        // 本周一应只计入 00:00~02:00 的 2 小时
        const summary = TimeAggregator.weeklySummary(s, 0);
        assert.strictEqual(summary.totalMs, 2 * 3600000, '上周日 1h 被剔除，仅本周一 2h 计入本周摘要');
    });
});

describe('TimeAggregator：多周趋势与比例刻度计算', () => {
    it('多周趋势周上限比例计算：未超限时达标分割线恒定居中靠右 75%，超限时等比向左收敛', () => {
        // 场景 1：用户截图场景（设定 40h，本周 2h 40m，其余周 0s）
        const r1 = computeTrendScale([2 * 3600000 + 40 * 60000, 0, 0, 0], 40, true);
        assert.strictEqual(r1.dividerPct, 75.0, '未超限时达标线必须精确位于 75% 居中偏右位置');
        assert.ok(r1.pcts[0] > 4.9 && r1.pcts[0] < 5.1, '2h40m 占 53.33h 刻度应约 5.0%');
        assert.strictEqual(r1.pcts[1], 0);

        // 场景 2：恰好达到 40h 上限
        const r2 = computeTrendScale([40 * 3600000, 20 * 3600000, 0, 0], 40, true);
        assert.strictEqual(r2.dividerPct, 75.0, '达标时分割线依然处于 75%');
        assert.strictEqual(r2.pcts[0], 75.0, '40h 工时条恰好触及 75% 分割线');

        // 场景 3：某周严重超限（50h > 40h）
        const r3 = computeTrendScale([50 * 3600000, 30 * 3600000, 0, 0], 40, true);
        assert.ok(r3.dividerPct < 75.0, '超限时分割线等比向左收敛留出头部');
        assert.ok(r3.pcts[0] > r3.dividerPct, '50h 进度条必须明显跨越分割线向右延伸');

        // 场景 4：未开启周上限
        const r4 = computeTrendScale([10 * 3600000, 5 * 3600000], 40, false);
        assert.strictEqual(r4.dividerPct, 0, '未开启时无分割线');
        assert.strictEqual(r4.pcts[0], 100.0, '未开启时最大工时为 100%');
    });

    it('weeklyTrend 窗口化聚合：同时支持原始会话与折叠沉淀桶 dailyTotals', () => {
        const mondayMs = parseLocalDate(TimeAggregator.weekStartStr(new Date()));
        const mDate = new Date(mondayMs);
        // 上上周一
        const twoWeeksAgoMonday = new Date(mDate.getFullYear(), mDate.getMonth(), mDate.getDate() - 14);
        const twoWeeksAgoStr = localDateStr(twoWeeksAgoMonday.getTime());

        const dailyTotals = {
            [twoWeeksAgoStr]: { totalMs: 5 * 3600000, sessionCount: 2 },
        };

        const currentWeekSession = [{
            startMs: mondayMs + 3600000,
            endMs: mondayMs + 2 * 3600000,
            durationMs: 3600000,
        }];

        const trend = TimeAggregator.weeklyTrend(currentWeekSession, 4, 0, dailyTotals);
        assert.strictEqual(trend.length, 4, '应生成 4 周趋势');
        assert.strictEqual(trend[0].totalMs, 3600000, '本周包含原始会话 1h');
        assert.strictEqual(trend[2].totalMs, 5 * 3600000, '上上周包含折叠桶 5h');
    });

    it('双轨图表数据契约：last7Days 与 dailyDetail 满足人工与 AI 绝对守恒律与比例计算', () => {
        const todayStr = TimeAggregator.todayStr();
        const [y, m, d] = todayStr.split('-').map(Number);
        const s1Start = new Date(y, m - 1, d, 10, 0, 0).getTime();
        const s1End = new Date(y, m - 1, d, 11, 0, 0).getTime();
        const s2Start = new Date(y, m - 1, d, 14, 0, 0).getTime();
        const s2End = new Date(y, m - 1, d, 15, 0, 0).getTime();

        // 创建两个会话：
        // 会话 1：10:00 - 11:00 (1h)，人工 40m，AI 20m
        // 会话 2：14:00 - 15:00 (1h)，纯 AI 60m
        const s1 = {
            startMs: s1Start,
            endMs: s1End,
            durationMs: s1End - s1Start,
            manualMs: 40 * 60000,
            aiMs: 20 * 60000,
        };
        const s2 = {
            startMs: s2Start,
            endMs: s2End,
            durationMs: s2End - s2Start,
            manualMs: 0,
            aiMs: 3600000,
        };

        // 1. 测试 last7Days
        const days = TimeAggregator.last7Days([s1, s2], 0, 'zh-CN');
        assert.strictEqual(days.length, 7);
        const todayBucket = days[days.length - 1];
        assert.strictEqual(todayBucket.totalMs, 7200000, '今日总时长 2h');
        assert.strictEqual(todayBucket.manualMs, 40 * 60000, '今日手动工时 40m');
        assert.strictEqual(todayBucket.aiMs, 80 * 60000, '今日 AI 工时 80m');
        assert.strictEqual(todayBucket.manualMs + todayBucket.aiMs, todayBucket.totalMs, '时间守恒律');
        assert.strictEqual(todayBucket.manualRatio, 33, '手动比例约 33%');
        assert.strictEqual(todayBucket.aiRatio, 67, 'AI 比例约 67%');
        assert.strictEqual(todayBucket.manualRatio + todayBucket.aiRatio, 100, '百分比和为 100%');

        // 2. 测试 dailyDetail 的 24 小时桶
        const detail = TimeAggregator.dailyDetail([s1, s2], todayStr);
        assert.strictEqual(detail.totalMs, 7200000);
        const h10 = detail.hourly.find(h => h.hour === 10);
        assert.ok(h10, '应存在 10 点桶');
        assert.strictEqual(h10.totalMs, 3600000);
        assert.strictEqual(h10.manualMs, 40 * 60000);
        assert.strictEqual(h10.aiMs, 20 * 60000);
        assert.strictEqual(h10.manualRatio, 67);
        assert.strictEqual(h10.aiRatio, 33);

        const h14 = detail.hourly.find(h => h.hour === 14);
        assert.ok(h14, '应存在 14 点桶');
        assert.strictEqual(h14.totalMs, 3600000);
        assert.strictEqual(h14.manualMs, 0);
        assert.strictEqual(h14.aiMs, 3600000);
        assert.strictEqual(h14.manualRatio, 0);
        assert.strictEqual(h14.aiRatio, 100);
    });
});
