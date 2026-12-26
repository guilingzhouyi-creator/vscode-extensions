# 卡拉尔世界引擎 · 模组开发者套件 (Kalar World Engine Modding SDK)

> [!NOTE]
> **【核心定位】**：本套件是卡拉尔世界引擎（Kalar World Engine）面向第三方人类开发者与自主推演 Agent 的官方软件开发套件（Modding SDK）。基于**声明式数据驱动**与**因果图元解耦**架构，提供三层模组分级体系（Tier 1/2/3）、统一命令行门面（`kalar-mod`）、全量 28 项强类型 JSON Schema 契约字典、开发者集成工作台与离线自愈检查工具链，无需依赖引擎内部源码即可完成研发、测试与 `.kmod` 发布。

---

## 🏛️ 一、 模组分级架构体系 (Tier Hierarchy)

卡拉尔引擎采用分层解耦、自底向上兼容的模组分级标准，满足从极简纯文字剧情到全量视听增强、乃至底层世界规则大魔改的多元开发需求：

```mermaid
graph TD
    classDef t1 fill:#2d3748,stroke:#4a5568,stroke-width:2px,color:#fff;
    classDef t2 fill:#1a365d,stroke:#2b6cb0,stroke-width:2px,color:#fff;
    classDef t3 fill:#22543d,stroke:#38a169,stroke-width:2px,color:#fff;

    T1["Tier 1: 纯逻辑与剧情命途包 (TIER_1_LOGIC)<br/>• pack.json / routing_rules.json / destinies.json / dag_graphs / i18n<br/>• 纯静态 JSON 声明，体积极小 (<100KB)，零外置多媒体依赖"]:::t1
    T2["Tier 2: 视听与艺术资产增强包 (TIER_2_AUDIOVISUAL)<br/>• 包含 Tier 1 全部逻辑能力<br/>• assets/ (PNG/WebP 纹理, OGG/WAV 音频, OGV 视频, TTF/OTF 字体, GDShader, GLTF/GLB 模型)<br/>• assets/manifest.json (SHA-256 指纹清单与配额约束)"]:::t2
    T3["Tier 3: 全局大魔改规则包 (TIER_3_OVERHAUL)<br/>• 包含 Tier 1 与 Tier 2 全部能力<br/>• content/ (world, items, skills, rules, entities 等模块化目录)<br/>• 支持 MERGE / REPLACE_ENTRY / TOTAL_PURGE 参数化差分覆写"]:::t3

    T1 --> T2
    T2 --> T3
```

### 1. Tier 1: 纯逻辑与剧情命途包 (`TIER_1_LOGIC`)
- **定位**：轻量级叙事与创角扩展包，专注于剧情分支拓扑、出身背景、因果天赋守恒与本地化文本。
- **物理组成**：标准核心文件集（`pack.json`、`routing_rules.json`、`destinies.json`、`dag_graphs/`、`i18n/`）。
- **核心特性**：纯静态声明式 JSON，零多媒体依赖，支持热重载与无头推演高频验证。

### 2. Tier 2: 视听与艺术资产增强包 (`TIER_2_AUDIOVISUAL`)
- **定位**：在剧情逻辑之上注入自定义多媒体资产（立绘、场景插画、UI 音效、背景音乐、`.ogv` 过场视频、`.ttf`/`.otf` 字体、纯文本 `.gdshader` 着色器与 `.gltf`/`.glb` 模型）。
- **物理组成**：Tier 1 结构 + `assets/manifest.json` + `assets/` 物理资源目录。
- **核心特性**：受路径沙箱保护，通过受控虚拟协议 `mod://<pack_id>/assets/...` 寻址；经 `cook` 工具校验白名单与体积配额并生成 SHA-256 指纹，严禁包含任何可执行文件。

### 3. Tier 3: 全局大魔改规则包 (`TIER_3_OVERHAUL`)
- **定位**：对底层世界观规则、空间探索阻抗、物品原型、战技卡牌与参数化公式常量进行深度重塑。
- **物理组成**：Tier 1 & Tier 2 完整架构 + `content/` 模块化目录（含 `world/`, `items/`, `skills/`, `rules/`, `entities/`）。
- **核心特性**：声明式差分覆写语义（`MERGE` 追加合并、`REPLACE_ENTRY` 条目替换、`TOTAL_PURGE` 全量清洗），并在卸载或切换存档时原子还原出厂基线。

---

## 📁 二、 物理目录拓扑结构 (Directory Topology)

```text
mod_sdk/
├── bin/                                    # 独立跨平台 CLI 启动入口 (kalar-mod.bat / kalar-mod.sh)
├── docs/                                   # 【权威规范库】面向外部开发者与 Agent 的全文规范
│   ├── SPECIFICATION.md                    # 模组核心架构、装配裁决与完整错误码字典
│   ├── AGENT_INTERACTION.md                # Agent STDIO 无头推演、HUD 遥测与统一信封契约
│   ├── ART_AND_ASSETS_GUIDE.md             # Tier 2/3 媒体白名单、体积配额与路径沙箱指南
│   ├── TOTAL_CONVERSION_SPEC.md            # Tier 3 全局大魔改差分覆写与零脚本边界规范
│   └── COMPANION_PROTOCOL.md               # 非侵入式伴侣观察总线、本地 IPC 与黑匣子诊断协议
├── schemas/                                # 【28 项强类型 JSON Schema 契约字典】
│   ├── 基础与拓扑契约: pack / destinies / dag_graph / routing_rules / assets_manifest / bundle_manifest / kdat_manifest / workbench_config
│   ├── Agent 与通信协议: observation / action / agent_hud_telemetry_packet / agent_action_packet / client_request_envelope / unified_response_envelope / esc_menu_action_payload
│   └── 领域规则与魔改覆写: game_rules / items / skills / world / world_topology / quests / entities / event_probability / races_catalog / narratives_overlay / copywriting_overlay / cutscene_manifest / realm_mod_manifest
├── templates/                              # 【分级脚手架模板】starter_story / audio_visual_pack / total_conversion_sample
├── examples/                               # 【实战范例】custom_hud_theme 与 companion_ipc 跨进程客户端示例
├── tools/                                  # 【开发者工具箱】kalar_mod.py / scaffold_mod.py / check_mod.py / cook_assets.py / preview_mod.py / play_mod.py / kalar_protocol_client.py / kalar_workbench.py
├── capabilities.json                       # 【能力真源字典】当前引擎版本可用种族、节点类型、占位符、错误码与协议能力枚举
├── MOD_SPEC.md                             # 【契约速查手册】开发者快速参考指南与真源能力表
└── README.md                               # 【本文件】SDK 全景导览与 CLI 使用手册
```

---

## 🛠️ 三、 统一命令行工具指南 (`kalar-mod`)

SDK 提供统一的开发者 CLI 工具门面 `mod_sdk/tools/kalar_mod.py`（跨平台兼容 Python 3.10+，亦可通过 `mod_sdk/bin/kalar-mod.sh` 或 `kalar-mod.bat` 直接唤起）：

```bash
# 查看 CLI 版本与完整子命令帮助
python mod_sdk/tools/kalar_mod.py --version
python mod_sdk/tools/kalar_mod.py --help
```

### 1. `init` —— 脚手架工程骨架初始化

```bash
# 初始化 Tier 1 纯逻辑剧情模组
python mod_sdk/tools/kalar_mod.py init --id my_prologue --name "苍白边境要塞" --tier 1 --output-dir ./mods/my_prologue

# 初始化 Tier 2 视听艺术增强模组
python mod_sdk/tools/kalar_mod.py init --id my_audiovisual --name "北地风暴视听包" --tier 2 --output-dir ./mods/my_audiovisual

# 初始化 Tier 3 全局大魔改规则模组
python mod_sdk/tools/kalar_mod.py init --id my_overhaul --name "极夜重构大魔改" --tier 3 --output-dir ./mods/my_overhaul
```

| 参数选项 | 类型 | 默认值 | 说明与语义 |
| :--- | :---: | :---: | :--- |
| `--id` | String | 必需 | 模组全局唯一 ID（小写字母、数字与下划线） |
| `--name` | String | 必需 | 模组人类可读显示名称 |
| `--tier` | Integer | `1` | 模组分级：`1`（`TIER_1_LOGIC`）、`2`（`TIER_2_AUDIOVISUAL`）、`3`（`TIER_3_OVERHAUL`） |
| `--race` | String | `HUMAN` | 绑定的基础种族 ID（以 `capabilities.json` 为准） |
| `--output-dir` | Path | 当前目录下 `<id>` | 目标输出目录路径 |
| `--with-destiny` / `--no-destiny` | Flag | `--with-destiny` | 是否包含命途扩展骨架 (`destinies.json`) |
| `--inline-text` | Flag | `False` | 在 DAG 节点内嵌示例文案（保留 i18n 回退能力） |

### 2. `check` —— 纯静态自愈诊断门禁

校验 JSON Schema 合法性、因果 DAG 连通性（排环与孤儿/死胡同拦截）、占位符白名单及多包主键/互斥冲突：

```bash
python mod_sdk/tools/kalar_mod.py check ./mods/my_prologue
python mod_sdk/tools/kalar_mod.py check ./mods/my_prologue --check-multi ./mods/another_mod
python mod_sdk/tools/kalar_mod.py check ./mods/my_prologue --json
```

### 3. `cook` —— 视听资产校验与指纹清单生成

扫描 `assets/` 目录，校验证书级白名单（`.png`, `.webp`, `.ogg`, `.wav`, `.ogv`, `.ttf`, `.otf`, `.gdshader`, `.gltf`, `.glb`）、拦截可执行脚本与二进制文件、核验单文件与总包配额并生成 SHA-256 清单 `assets/manifest.json`：

```bash
python mod_sdk/tools/kalar_mod.py cook ./mods/my_audiovisual
python mod_sdk/tools/kalar_mod.py cook ./mods/my_audiovisual --check --json
```

### 4. `preview` & `play` —— 无头剧情演习与 Agent 交互推演

```bash
# 打印 DAG 拓扑摘要与无头剧情模拟
python mod_sdk/tools/kalar_mod.py preview ./mods/my_prologue --simulate --race HUMAN

# 自动端到端验收推演并输出战报
python mod_sdk/tools/kalar_mod.py play ./mods/my_prologue

# 启动 Agent STDIO NDJSON 双向交互模式（支持 --with-hud 输出主页 HUD 遥测流）
python mod_sdk/tools/kalar_mod.py play ./mods/my_prologue --interactive --json
```

### 5. `pack` / `bake` / `dev` / `inspect` / `workbench` / `dispatch`

```bash
# 校验并编译打包为纯声明式生产归档包 (.kmod) 或 zip
python mod_sdk/tools/kalar_mod.py pack ./mods/my_prologue -o ./dist/my_prologue.kmod

# 开发调试阶段一体化完成：静态检查 + 资产烹饪 + 无头推演 + .kmod 编译封装并部署
python mod_sdk/tools/kalar_mod.py dev ./mods/my_prologue --simulate --pack

# 查看 .kmod 二进制段指纹或逆向导出为调试用 JSON 目录
python mod_sdk/tools/kalar_mod.py inspect ./dist/my_prologue_v1.0.0.kmod
python mod_sdk/tools/kalar_mod.py inspect ./dist/my_prologue_v1.0.0.kmod --export-json ./debug_extract/

# 离线构造并校验全域统一协议请求信封（HUMAN_UI / AGENT）
python mod_sdk/tools/kalar_mod.py dispatch --actor AGENT --domain ESC_MENU --action ESC_QUERY_READINESS --json

# 工作台自动化自检与 .kmod 归档包完整性验证
python mod_sdk/tools/kalar_mod.py workbench --self-test
python mod_sdk/tools/kalar_mod.py workbench --verify ./dist/my_prologue.kmod
```

### 6. 运行时接入与能力边界概览
- **外部安装发现目录**：引擎扫描 `<game_dir>/mods/`、`<game_dir>/mods/narratives/`、`<user_data>/mods/` 与 `<user_data>/mods/narratives/`，同时兼容散装 JSON 目录与 `.kmod` 归档包。
- **Tier 1**：完整支持 `pack.json`、`routing_rules.json`、`destinies.json`、`dag_graphs/` 与 `i18n/`。
- **Tier 2**：经 `cook` 校验格式白名单与 SHA-256 清单后，通过 `mod://<pack_id>/assets/...` 沙箱加载。
- **Tier 3**：覆盖 `content/world/`、`content/items/`、`content/skills/` 与 `content/rules/`（`MERGE` / `REPLACE_ENTRY` / `TOTAL_PURGE`），并在退出或切回原版存档时原子清除；`content/entities/` 等新增领域 Schema 已同步冻结预留以支持后续扩展。

---

## 🔄 四、 创作者标准开发工作流

```mermaid
flowchart LR
    A["1. kalar-mod init<br/>生成合规工程骨架"] --> B["2. 编写模组内容<br/>(DAG / 文案 / 媒体 / 规则)"]
    B --> C{"是否包含视听资产?"}
    C -- "是" --> D["3. kalar-mod cook<br/>审计资产并生成 SHA-256 清单"]
    C -- "否" --> E["4. kalar-mod check<br/>静态契约与多包冲突诊断"]
    D --> E
    E --> F["5. kalar-mod preview / play<br/>无头模拟与 Agent 交互验收"]
    F --> G["6. kalar-mod pack / dev<br/>封装为标准化 .kmod 分发包"]
    G --> H["7. workbench --verify 验证并部署至 mods/"]
```

---

## ✅ 五、 开发者本地自检与包体完整性核验

正式发布或提交社区审核前，建议使用套件内建门禁命令逐项核验能力契约匹配度（所有枚举真源均以随套件分发的 `capabilities.json` 为准）：

```bash
# 1. 对目标 MOD 目录执行严格静态诊断（支持 --check-multi 多包协同冲突检测）
python mod_sdk/tools/kalar_mod.py check ./mods/my_mod --json

# 2. 若包含 Tier 2/3 资源，校验 assets/manifest.json 零漂移
python mod_sdk/tools/kalar_mod.py cook ./mods/my_mod --check

# 3. 核验打包后 .kmod 归档包签名与校验和完整性
python mod_sdk/tools/kalar_mod.py workbench --verify ./dist/my_mod.kmod
```

---

## 📚 六、 官方权威专题规范索引

| 规范文档路径 | 核心内容与职责说明 |
| :--- | :--- |
| [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md) | **模组核心架构与数据契约全景规范**：分层结构、多包装配规则、2026 版 `pack.json` 信任字段及全量错误码字典。 |
| [`docs/ART_AND_ASSETS_GUIDE.md`](docs/ART_AND_ASSETS_GUIDE.md) | **视听多媒体资产制作与安全准入规范**：格式白名单、单文件与整包配额、`mod://` 虚拟寻址及缺省回退保证。 |
| [`docs/TOTAL_CONVERSION_SPEC.md`](docs/TOTAL_CONVERSION_SPEC.md) | **全局大魔改规则覆写规范**：`content/` 目录约定、`MERGE`/`REPLACE_ENTRY`/`TOTAL_PURGE` 差分语义与零脚本安全沙箱。 |
| [`docs/AGENT_INTERACTION.md`](docs/AGENT_INTERACTION.md) | **Agent 无头交互式推演协议**：STDIO NDJSON 流式会话、主页 HUD 实时遥测（`3000ms` 人类独占租约）与统一 `dispatch` 信封。 |
| [`docs/COMPANION_PROTOCOL.md`](docs/COMPANION_PROTOCOL.md) | **伴侣观察总线与本地 IPC 协议**：只读事件主题、`kalar.companion.ipc.v1` 本地回环接口及黑匣子诊断转储契约。 |
| [`examples/README.md`](examples/README.md) | **参考范例与 IPC 客户端指引**：包含 `custom_hud_theme` 主题包与 Python / Node.js 无依赖 IPC 联调客户端。 |
