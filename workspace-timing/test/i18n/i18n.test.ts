/**
 * i18n — 语言内核与面板词条完整性单测
 *
 * 1) locale 解析与热切换（语言源经参数注入，纯 Node 运行）
 * 2) 面板词条完整性：dashboardTemplate 中引用的每个 labels key，
 *    必须在 zh-CN 与 en 两套字典中同时存在（防漏译渲染成 undefined）
 */
import assert from 'node:assert';
import fs from 'node:fs';
import path from 'node:path';
import { loadCompiled } from '../fixtures/fakes';

// TS export default 经 commonjs 编译后位于 .default；做兼容解包
function loadDict(name) {
  const mod = loadCompiled('i18n/' + name);
  return mod.default ?? mod;
}

const zhCN = loadDict('zh-cn.js');
const en = loadDict('en.js');
const i18n = loadCompiled('i18n/index.js');
const { init, setLocale, currentLocale, resolveLocale, labelsWithPrefix, t } = i18n;

// 从编译后的模板中提取全部 labels 引用：labels['key'] 与 L['key']
function extractTemplateLabelKeys() {
  const file = path.join(__dirname, '../../out/presentation/dashboard-template.js');
  const src = fs.readFileSync(file, 'utf8');
  const keys = new Set<string>();
  for (const m of src.matchAll(/(?:labels|L)\[(?:'|")([^'"]+)(?:'|")\]/g)) {
    keys.add(m[1]);
  }
  return [...keys];
}

describe('i18n（语言内核）', () => {
  it('resolveLocale：显式指定优先于 VS Code 语言', () => {
    assert.strictEqual(resolveLocale('en', 'zh-CN'), 'en');
    assert.strictEqual(resolveLocale('zh-CN', 'en'), 'zh-CN');
  });

  it('resolveLocale(auto/未指定)：跟随注入的 VS Code 语言', () => {
    assert.strictEqual(resolveLocale(undefined, 'zh-CN'), 'zh-CN');
    assert.strictEqual(resolveLocale('auto', 'en'), 'en');
    assert.strictEqual(resolveLocale(undefined, 'ja'), 'en', '非 zh 开头回退 en');
  });

  it('init：按解析结果装载语言包', () => {
    init('auto', 'en');
    assert.strictEqual(currentLocale(), 'en');
    assert.strictEqual(t()['panel.title'], en['panel.title']);

    init('auto', 'zh-CN');
    assert.strictEqual(currentLocale(), 'zh-CN');
    assert.strictEqual(t()['panel.title'], zhCN['panel.title']);
  });

  it('setLocale：运行期热切换（无需重新 init）', () => {
    init('zh-CN');
    setLocale('en');
    assert.strictEqual(currentLocale(), 'en');
    assert.strictEqual(t()['cmd.enabled'], en['cmd.enabled']);
    setLocale('zh-CN');
    assert.strictEqual(t()['cmd.enabled'], zhCN['cmd.enabled']);
  });
});

describe('i18n（面板词条完整性）', () => {
  const templateKeys = extractTemplateLabelKeys();

  it('模板中存在可提取的词条引用（防提取逻辑失效）', () => {
    assert.ok(templateKeys.length >= 50, '引用数异常偏少: ' + templateKeys.length);
  });

  it('模板引用的每个 key 在两套字典中都存在且非空', () => {
    const missing = [];
    for (const key of templateKeys) {
      if (!(key in zhCN) || !String(zhCN[key]).length) missing.push('zh-CN:' + key);
      if (!(key in en) || !String(en[key]).length) missing.push('en:' + key);
    }
    assert.deepStrictEqual(missing, [], '缺失或空词条: ' + missing.join(', '));
  });

  it('labelsWithPrefix：只返回指定前缀的词条', () => {
    init('zh-CN');
    const labels = labelsWithPrefix(['panel.', 'confirm.']);
    assert.ok(Object.keys(labels).length >= templateKeys.length,
      'labels 应至少覆盖模板全部引用');
    for (const key of Object.keys(labels)) {
      assert.ok(key.startsWith('panel.') || key.startsWith('confirm.'),
        '混入意外前缀: ' + key);
    }
  });

  it('视觉契约：面板模板自定义 CSS 变量在 :root 中 100% 定义（防 SVG fill 回退黑字）', () => {
    const { buildDashboardHtml } = loadCompiled('presentation/dashboard-template.js');
    init('zh-CN');
    const html = buildDashboardHtml({
      nonce: 'nonce-123456',
      cspSource: 'vscode-webview://test',
      lang: 'zh-CN',
      labels: labelsWithPrefix(['panel.', 'confirm.']),
    });
    const rootBlock = (html.match(/:root\s*\{([\s\S]*?)\}/) || [])[1] || '';
    const definedVars = new Set(
      [...rootBlock.matchAll(/(--[a-zA-Z0-9-]+)\s*:/g)].map(m => m[1])
    );
    const usedVars = new Set(
      [...html.matchAll(/var\(\s*(--[a-zA-Z0-9-]+)/g)]
        .map(m => m[1])
        .filter(v => !v.startsWith('--vscode-'))
    );
    const undefinedVars = [...usedVars].filter(v => !definedVars.has(v));
    assert.deepStrictEqual(undefinedVars, [], '未在 :root 定义的 CSS 变量: ' + undefinedVars.join(', '));
  });

  it('视觉契约：活跃曲线文字锁定鲜亮纯白 (#ffffff) 且支持全宽自适应', () => {
    const { buildDashboardHtml } = loadCompiled('presentation/dashboard-template.js');
    init('zh-CN');
    const html = buildDashboardHtml({
      nonce: 'nonce-123456',
      cspSource: 'vscode-webview://test',
      lang: 'zh-CN',
      labels: labelsWithPrefix(['panel.', 'confirm.']),
    });
    assert.ok(/\.ac-pill-text\s*\{[\s\S]*?fill:\s*#ffffff;/i.test(html), '.ac-pill-text 须为 #ffffff');
    assert.ok(/\.ac-pill-text\.is-peak\s*\{[\s\S]*?fill:\s*#ffffff;/i.test(html), '.ac-pill-text.is-peak 须为 #ffffff');
    assert.ok(/\.ac-axis-date\s*\{[\s\S]*?fill:\s*#ffffff;/i.test(html), '.ac-axis-date 须为 #ffffff');
    assert.ok(/\.ac-axis-val\s*\{[\s\S]*?fill:\s*#ffffff;/i.test(html), '.ac-axis-val 须为 #ffffff');
    assert.ok(html.includes('el.clientWidth'), 'renderActiveCurve 须动态读取容器宽度 el.clientWidth');
    assert.ok(html.includes("window.addEventListener('resize'"), '须监听窗口 resize 自适应重绘');
  });

  it('展示文案契约：通知与设置描述不得暴露底层存储与内部范围术语', () => {
    const forbidden = /totalMs=|journalFlushed=|globalSynced|64~65536|扩展点占位/;
    for (const [k, v] of Object.entries(zhCN)) {
      assert.ok(!forbidden.test(String(v)), `zh-CN[${k}] 暴露内部技术术语: ${v}`);
    }
    for (const [k, v] of Object.entries(en)) {
      assert.ok(!forbidden.test(String(v)), `en[${k}] 暴露内部技术术语: ${v}`);
    }
  });

  it('脚本契约：renderTodayDetail 声明包含 isDualTrack 形参且 updateUI 具有防御容灾保护', () => {
    const { buildDashboardScript } = loadCompiled('presentation/dashboard-script.js');
    const script = buildDashboardScript({});
    assert.ok(script.includes('function renderTodayDetail(detail, isDualTrack)'), 'renderTodayDetail 必须声明 isDualTrack 参数以防 ReferenceError');
    assert.ok(script.includes('renderHeatmap failed'), 'updateUI 应包含 renderHeatmap 容灾防御');
    assert.ok(script.includes('renderActiveCurve failed'), 'updateUI 应包含 renderActiveCurve 容灾防御');
  });
});
