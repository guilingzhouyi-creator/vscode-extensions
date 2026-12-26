# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · 生命周期与游戏设置协议契约)
# 文件路径: res://backend/contracts/protocols/lifecycle_protocol.gd
# 架构定位: Declarative Protocol Contract / Action Constants
# 依赖与触发: 上游: LifecycleProtocolHandler, GameSettingsProtocolHandler, RealLifecycleService,
# RealGameSettingsService | 下游: 无
# 职责说明: 单源声明客户端暂停、软退出回账号首页、优雅停机、强制停机及游戏音画设置协议常量
# 退出语义与设计依据: 纯静态契约常量类；设计依据: 对称生命周期解体与设置回滚守护契约 (Inv-SYMMETRIC-TEARDOWN-4)
# ==============================================================================

## LifecycleProtocol：应用生命周期停机控制与游戏设置双域协议常量契约
class_name LifecycleProtocol
extends RefCounted

const DOMAIN_LIFECYCLE: String = "lifecycle" # 生命周期域调度标识
const DOMAIN_GAME_SETTINGS: String = "game_settings" # 游戏设置域调度标识

const ACTION_PAUSE_GAME: String = "PAUSE_GAME" # 暂停游戏主循环动作标识
const ACTION_RESUME_GAME: String = "RESUME_GAME" # 恢复游戏主循环运行动作标识
const ACTION_LOGOUT_TO_MENU: String = "LOGOUT_TO_MENU" # 保存并退回账号首页动作标识
const ACTION_REQUEST_GRACEFUL_SHUTDOWN: String = "REQUEST_GRACEFUL_SHUTDOWN" # 执行安全优雅停机退出游戏动作标识
const ACTION_FORCE_SHUTDOWN: String = "FORCE_SHUTDOWN" # 执行强制降级停机恢复动作标识

const ACTION_GET_GAME_SETTINGS: String = "GET_GAME_SETTINGS" # 读取权威游戏设置快照动作标识
const ACTION_APPLY_GAME_SETTINGS: String = "APPLY_GAME_SETTINGS" # 提交并应用游戏设置增量更新动作标识
const ACTION_CONFIRM_GAME_SETTINGS: String = "CONFIRM_GAME_SETTINGS" # 确认待验证分辨率变更动作标识
const ACTION_RESET_GAME_SETTINGS: String = "RESET_GAME_SETTINGS" # 重置游戏设置为权威默认值动作标识
