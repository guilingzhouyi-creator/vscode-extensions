# WebGames 全源码体系化技术文档库

> 本文档库面向 **WebGames（卡拉尔世界引擎，Kalar World Engine）** 当前运行中的全部源码、配置、模组工具链、测试套件与自动化门禁脚本，按实际工程拓扑建立 1:1 技术白皮书。
> 本文档库仅描述**当前代码事实与运行时契约**，独立于活跃施工案卷（[路线图/](../路线图/路线图总索引.md)）与历史封存档案（[归档库/](../归档库/卡拉尔全宗档案总目录与元数据库.md)）。

---

## 一、定位与阅读约定

| 维度 | 本库（`docs/源码文档/`） | 施工文档库（`docs/路线图/`） | 封存档案库（`docs/归档库/` 等） |
| :--- | :--- | :--- | :--- |
| **核心职责** | 阐明当前源码结构、接口契约、状态机与不变量 | 承接在途变更计划与四阶段施工细则 | 只读保存历史分卷需求与验收档号凭证 |
| **描述视角** | 现态架构与运行时真实行为 | 变更步骤与 DoD 检查单 | 历史决策与阶段性封存记录 |
| **维护触发** | 源码架构、配置模型或门禁脚本发生演化时同步修订 | 按施工周期立卷与归档 | 严禁篡改 |

---

## 二、分卷目录与源码映射

| 分卷目录 | 映射源码范围 | 核心内容 | 入口索引 |
| :--- | :--- | :--- | :--- |
| `00_架构总览/` | 全仓横切架构 | 四层单向依赖、配置驱动、确定性与并发基线、前后端解耦协议 | [00_架构总览/README.md](00_架构总览/README.md) |
| `01_后端基础设施/` | `backend/infrastructure/`（<!-- WG-SYNC:BEGIN wg_infra_gd -->78<!-- WG-SYNC:END wg_infra_gd --> 个 `.gd`） | 配置与加载器、EventBusCore、日志脱敏审计、原子持久化、对象池与过场媒体 | [01_后端基础设施/README.md](01_后端基础设施/README.md) |
| `02_后端跨域底座/` | `backend/domains/` 豁免基础设施域（<!-- WG-SYNC:BEGIN wg_domains_exempt -->3<!-- WG-SYNC:END wg_domains_exempt --> 目录，<!-- WG-SYNC:BEGIN wg_domains_exempt_gd -->25<!-- WG-SYNC:END wg_domains_exempt_gd --> 个 `.gd`） | 契约注册与完备性基线、全域生命周期治理、版本与灰度激活门禁 | [02_后端跨域底座/README.md](02_后端跨域底座/README.md) |
| `03_后端业务领域/` | `backend/domains/` <!-- WG-SYNC:BEGIN wg_domains_biz -->47<!-- WG-SYNC:END wg_domains_biz --> 个业务域（<!-- WG-SYNC:BEGIN wg_domains_biz_gd -->357<!-- WG-SYNC:END wg_domains_biz_gd --> 个 `.gd`） | 按四大能力集群 1:1 对齐源码目录的领域实体、求解器、状态机与配置契约 | [03_后端业务领域/README.md](03_后端业务领域/README.md) |
| `04_前端表现层/` | `frontend/`（<!-- WG-SYNC:BEGIN wg_frontend_gd -->213<!-- WG-SYNC:END wg_frontend_gd --> 个 `.gd` + <!-- WG-SYNC:BEGIN wg_frontend_tscn -->28<!-- WG-SYNC:END wg_frontend_tscn --> 个 `.tscn`） | 启动引导、导航状态机、领域边界容器、事件桥接、主题组件与业务视图目录 | [04_前端表现层/README.md](04_前端表现层/README.md) |
| `05_配置与本地化体系/` | `config/`（<!-- WG-SYNC:BEGIN wg_config_json -->128<!-- WG-SYNC:END wg_config_json --> 个 JSON 配置表） | 基础设施表、领域核心/分表、物品原型、结构化文案、叙事模板与双语字典 | [05_配置与本地化体系/README.md](05_配置与本地化体系/README.md) |
| `06_开发工具与模组SDK/` | `dev_harness/`（<!-- WG-SYNC:BEGIN wg_dev_harness_gd -->6<!-- WG-SYNC:END wg_dev_harness_gd --> `.gd`）+ `mod_sdk/` | 快照调试捕获注入工具、`kalar-mod` CLI 工具链与模组 Schema 映射 | [06_开发工具与模组SDK/README.md](06_开发工具与模组SDK/README.md) |
| `07_测试基准与工程脚本/` | `tests/`（<!-- WG-SYNC:BEGIN wg_tests_gd -->173<!-- WG-SYNC:END wg_tests_gd --> `.gd`）+ `benchmarks/`（<!-- WG-SYNC:BEGIN wg_benchmarks_gd -->9<!-- WG-SYNC:END wg_benchmarks_gd --> `.gd`）+ `scripts/` | <!-- WG-SYNC:BEGIN wg_tests_suite_total -->157<!-- WG-SYNC:END wg_tests_suite_total --> 套注册测试与架构护栏、性能基准模型、跨平台门禁脚本库 | [07_测试基准与工程脚本/README.md](07_测试基准与工程脚本/README.md) |

---

## 三、命名与编写规范

1. **目录与文件命名真源**：统一登记于 [docs_governance_rules.json](../../scripts/config/docs_governance_rules.json) 的 `naming_rules`，受 [audit_docs.py](../../scripts/py/audit_docs.py) 强制校验。
2. **文件族划分规则**：
   - 分卷总览与专题文档采用 `NN_主题.md` 两位阿拉伯数字前缀（如 `01_分层拓扑与依赖规则.md`）。
   - 后端基础设施、跨域底座及 47 个业务领域文档严格采用源码目录同构的 `snake_case` 命名（如 `world_state.md` 对应 `backend/domains/world_state/`）。
   - 每个目录提供唯一入口 `README.md`。
3. **事实一致性原则**：文中引用的类名、函数签名、配置表名、事件信道与测试文件路径均以当前代码及 [domains.json](../../config/infrastructure/domains.json) 为唯一事实来源。
