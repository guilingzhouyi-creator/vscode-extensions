# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · 生命周期事件通道契约)
# 文件路径: res://backend/contracts/events/lifecycle_event_contract.gd
# 架构定位: Value Object DTO / Data Transport Model
# 依赖与触发: 上游: GameLifecycleService, GameLifecycleManager | 下游: 前端系统层, 门禁测试 | 配置:
# config/domains/lifecycle.json | 信号: EventBus 领域广播
# 职责说明: 收口生命周期与停机链路广播的事件频道名称，消除暂停、软登出与优雅停机事件名称字面量重复
# 退出语义与设计依据: 业务领域第一性原理与对称生命周期解体契约 (Inv-SYMMETRIC-TEARDOWN-4)
# ==============================================================================

## LifecycleEventContract：生命周期与停机领域事件通道单一真源契约
class_name LifecycleEventContract
extends RefCounted

const CHANNEL_PHASE_CHANGED: String = "lifecycle.phase_changed" # 生命周期状态阶段切换事件频道
const CHANNEL_GAME_PAUSED: String = "lifecycle.game_paused" # 游戏暂停事件频道
const CHANNEL_GAME_RESUMED: String = "lifecycle.game_resumed" # 游戏恢复事件频道
const CHANNEL_LOGOUT_TO_MENU_COMPLETED: String = "lifecycle.logout_to_menu_completed" # 软退出返回账号首页完成事件频道
const CHANNEL_SHUTDOWN_STARTED: String = "lifecycle.shutdown_started" # 优雅停机流程启动事件频道
const CHANNEL_SHUTDOWN_COMPLETED: String = "lifecycle.shutdown_completed" # 优雅停机流程完成事件频道
const CHANNEL_SESSION_REVOKED: String = "lifecycle.session_revoked" # 会话令牌撤销事件频道
const CHANNEL_SAVE_COMPLETED: String = "lifecycle.save_completed" # 停机前存档完成事件频道
const CHANNEL_INPUTS_FROZEN: String = "lifecycle.inputs_frozen" # 停机输入冻结事件频道
