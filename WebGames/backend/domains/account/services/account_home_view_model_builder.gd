# ==============================================================================
# 模块归属: 业务领域层 (Domains · 账号与凭据集群 (Account Domain))
# 文件路径: res://backend/domains/account/services/account_home_view_model_builder.gd
# 架构定位: Domain View Model Builder
# 依赖与触发: 上游: AuthService, UnifiedProtocolDispatcher | 下游: AccountRepository, GameConfig
# 配置与信号: 配置 config/domains/account/core.json
# 职责说明: 构造账号首页脱敏数据视图模型，汇总本地已知账号摘要与当前活跃登录态，隔离凭据明文。
# 退出语义与设计依据: 卡拉尔领域第一性原理 (Inv-SESSION-VAULT-3)
# ==============================================================================

## AccountHomeViewModelBuilder：账号首页视图模型构建器
class_name AccountHomeViewModelBuilder
extends RefCounted

const DOMAIN_ACCOUNT_CONFIG = "domains.account"

## 由本机宿主读取最近登录的账号摘要，供本机账号选择器使用。
static func get_local_recent_accounts() -> Array[Dictionary]:
	var repository := AccountRepository.get_instance()
	if not repository.is_loaded():
		repository.load_all()
	var max_recent := maxi(1, GameConfig.get_int(DOMAIN_ACCOUNT_CONFIG, "auth/home_view/max_recent_accounts", 10))
	var known_accounts: Array[Dictionary] = []
	var all_accounts := repository.get_all_accounts()
	var sorted_accounts: Array[AccountProfile] = []
	for account_key in all_accounts.keys():
		var account: AccountProfile = all_accounts[account_key]
		if account != null:
			sorted_accounts.append(account)
	sorted_accounts.sort_custom(func(left_account: AccountProfile, right_account: AccountProfile) -> bool:
		return left_account.last_login_timestamp_utc > right_account.last_login_timestamp_utc
	)
	for account in sorted_accounts:
		if known_accounts.size() >= max_recent:
			break
		known_accounts.append({
			"account_id": account.account_id,
			"username": account.username,
			"is_guest_mode": account.is_guest_mode,
			"last_login_timestamp_utc": account.last_login_timestamp_utc,
			"world_state_ref": account.world_state_ref,
			"slot_count": account.save_slot_summaries.size()
		})
	return known_accounts

## 构建公共账号首页投影，认证后仅包含当前账号的摘要。
static func build_account_home_view_model(session_token: String = "", locale: String = "") -> Dictionary:
	var effective_locale := locale if not locale.is_empty() else GameConfig.get_string(DOMAIN_ACCOUNT_CONFIG, "auth/home_view/default_locale", "zh-CN")
	var is_session_active := false
	var current_summary: Dictionary = {}
	if not session_token.is_empty():
		var token_validation := AuthService.validate_token(session_token)
		if bool(token_validation.get("success", false)):
			is_session_active = true
			var active_id := String(token_validation.get("account_id", ""))
			var active_account := AccountRepository.get_instance().find_by_id(active_id)
			var session_metadata := AuthService.get_session_masked_metadata(session_token)
			current_summary = {
				"account_id": active_id,
				"username": active_account.username if active_account != null else String(session_metadata.get("username", "")),
				"token_prefix": String(session_metadata.get("token_prefix", "")),
				"has_masked_token": bool(session_metadata.get("has_masked_token", false)),
				"slot_count": active_account.save_slot_summaries.size() if active_account != null else 0
			}
	# 4. 返回账号首页视图模型聚合字典
	return {
		"session_active": is_session_active,
		"current_account_summary": current_summary,
		"known_accounts": [],
		"known_account_count": 0,
		"gateway_ready": is_session_active,
		"locale": effective_locale
	}
