# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · 常驻主页 HUD 协议契约)
# 文件路径: res://backend/contracts/protocols/hud_resident_protocol.gd
# 架构定位: Declarative Protocol Contract / Action Constants
# 依赖与触发: 上游: UnifiedProtocolDispatcher, RealHudSyncService, BackendProtocolCatalog | 下游: 无
# 职责说明: 单源声明主页 HUD 常驻同步服务使用的世界状态域动作常量与标准化参数字段
# 退出语义与设计依据: 纯静态契约常量类；设计依据: 主页常驻 HUD 权威单向同步契约 (Inv-FE-BE-CONTRACT-1)
# ==============================================================================
## HudResidentProtocol：世界状态与主页常驻 HUD 同步服务协议契约
class_name HudResidentProtocol
extends RefCounted
const DOMAIN: String = "world_state" # 世界状态域调度标识
const ACTION_PULL_HUD_SNAPSHOT: String = "PULL_HUD_SNAPSHOT" # 拉取当前活跃世界权威 HUD 快照动作标识
const ACTION_TICK_WORLD_CLOCK: String = "TICK_WORLD_CLOCK" # 推进世界时钟并同步常驻 HUD 状态动作标识
const ACTION_AGENT_STEP: String = "AGENT_ACTION" # 执行单步智能体动作切片动作标识
const KEY_HUD_SNAPSHOT: String = "hud_snapshot" # 响应载荷键：权威 HUD 快照字典
const KEY_WORLD_ACTIVE: String = "world_active" # 响应载荷键：当前是否处于活跃世界会话
