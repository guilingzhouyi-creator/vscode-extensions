# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · HUD 与鉴权事件通道契约)
# 文件路径: res://backend/contracts/events/hud_event_contract.gd
# 架构定位: Value Object DTO / Data Transport Model
# 依赖与触发: 上游: AccountAuthService, WorldStateHudService | 下游: world_navigation, 前端领域边界 | 配置:
# config/domains/world_state/core.json | 信号: EventBus 领域广播
# 职责说明: 收口表现层公开事件频道白名单（遵循 EventBus "<domain>.<event>" 约定并由 GameConfig 读取）
# 退出语义与设计依据: 纯静态频道解析契约；设计依据: 领域事件通道单一真源与前后端解耦规范
# ==============================================================================
## HudEventContract：HUD 与鉴权事件通道静态解析契约
class_name HudEventContract
extends RefCounted
## 账户鉴权域注册完成事件通道
static func channel_auth_registered() -> String:
	return GameConfig.get_string("domains.account", "auth/channels/registered", "account.registered")
## 获取用户登录成功领域事件的频道标识
static func channel_auth_login_succeeded() -> String:
	return GameConfig.get_string("domains.account", "auth/channels/login_succeeded", "account.login_succeeded")
## 获取用户会话注销撤销领域事件的频道标识
static func channel_auth_session_revoked() -> String:
	return GameConfig.get_string("domains.account", "auth/channels/session_revoked", "account.session_revoked")
## 主页 HUD 状态同步通道
static func channel_hud_snapshot() -> String:
	return GameConfig.get_string("domains.world_state", "hud/channels/snapshot", "world_state.snapshot_published")
## 获取界面属性突变通知领域事件的频道标识
static func channel_hud_stat_mutated() -> String:
	return GameConfig.get_string("domains.world_state", "hud/channels/stat_mutated", "world_state.stat_mutated")
## 获取界面钱包余额变动领域事件的频道标识
static func channel_hud_wallet_mutated() -> String:
	return GameConfig.get_string("domains.world_state", "hud/channels/wallet_mutated", "world_state.wallet_mutated")
