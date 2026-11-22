# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · 创角与序章域协议契约)
# 文件路径: res://backend/contracts/protocols/character_prologue_protocol.gd
# 架构定位: Declarative Protocol Contract / Action Constants
# 依赖与触发: 上游: CharacterCreationProtocolHandler, RealCharacterService, RealPrologueService,
# BackendProtocolCatalog | 下游: 无
# 职责说明: 单源声明权威创角、命途预览以及序章启动/状态读取/推进/完结/跳过协议常量
# 退出语义与设计依据: 纯静态契约常量类；设计依据: 权威创角与序章交接链路契约 (Inv-FE-BE-CONTRACT-1)
# ==============================================================================

## CharacterPrologueProtocol：角色创建与序章演进双域协议常量契约
class_name CharacterPrologueProtocol
extends RefCounted

const DOMAIN_CHARACTER_CREATION: String = "character_creation" # 权威创角域调度标识
const DOMAIN_PROLOGUE: String = "prologue" # 序章剧情域调度标识

const ACTION_GET_CREATION_UI_SNAPSHOT: String = "GET_CREATION_UI_SNAPSHOT" # 拉取创角前端只读 UI 适配快照动作标识
const ACTION_ROLL_CHARACTER_PREVIEW: String = "ROLL_CHARACTER_PREVIEW" # 预览随机命途与六维属性分布动作标识
const ACTION_CREATE_AUTHORITATIVE_CHARACTER: String = "CREATE_AUTHORITATIVE_CHARACTER" # 执行权威创角与档案落盘动作标识

const ACTION_START_PROLOGUE: String = "START_PROLOGUE" # 启动角色序章剧情上下文动作标识
const ACTION_GET_PROLOGUE_STATE: String = "GET_PROLOGUE_STATE" # 查询当前序章阶段与文本状态动作标识
const ACTION_ADVANCE_PROLOGUE: String = "ADVANCE_PROLOGUE" # 提交序章分支选择推进剧情动作标识
const ACTION_COMPLETE_PROLOGUE: String = "COMPLETE_PROLOGUE" # 正常完结序章并交接大世界动作标识
const ACTION_SKIP_PROLOGUE: String = "SKIP_PROLOGUE" # 跳过序章剧情并交接大世界动作标识
