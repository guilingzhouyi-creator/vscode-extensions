# ==============================================================================
# 模块归属: 前端领域边界层 (Frontend · Domain Boundary Contracts)
# 文件路径: res://frontend/domain_boundary/contracts/account_home_snapshot.gd
# 架构定位: Account Home Overview Snapshot Contract
# 依赖与触发: 上游: RealAuthService, MockAuthService | 下游: AccountHomeView
# 职责说明: 承载账号首页脱敏视图模型（活跃账号摘要、访客标识、最近账号与世界档案摘要）。
# 退出语义与设计依据: 脱敏凭据隔离与快照双向序列化对等原则
# ==============================================================================

## AccountHomeSnapshot：账号首页只读展示快照
class_name AccountHomeSnapshot
extends "res://frontend/domain_boundary/contracts/frontend_snapshot.gd"

const SCHEMA_VERSION: int = 1

var active_account_id: String = ""
var active_username: String = ""
var is_guest_mode: bool = false
var has_active_session: bool = false
var active_world_reference: String = ""
var locale_code: String = ""
var known_accounts: Array = []

## 将当前账号首页快照序列化为等价字典结构
func to_dictionary() -> Dictionary:
	return {
		"schema_version": SCHEMA_VERSION,
		"active_account_id": active_account_id,
		"active_username": active_username,
		"is_guest_mode": is_guest_mode,
		"has_active_session": has_active_session,
		"active_world_reference": active_world_reference,
		"locale_code": locale_code,
		"known_accounts": known_accounts.duplicate(true)
	}

## 从后端首页视图模型字典反序列化为强类型 AccountHomeSnapshot
static func from_dictionary(snapshot_payload: Dictionary) -> AccountHomeSnapshot:
	var instance_entity := AccountHomeSnapshot.new()
	var active_section: Dictionary = read_dict(snapshot_payload, "active_account")
	if not active_section.is_empty():
		instance_entity.active_account_id = read_string(active_section, "account_id", "")
		instance_entity.active_username = read_string(active_section, "username", "")
		instance_entity.is_guest_mode = read_bool(active_section, "is_guest_mode", false)
		instance_entity.active_world_reference = read_string(active_section, "world_state_ref", "")
	else:
		instance_entity.active_account_id = read_string(snapshot_payload, "active_account_id", "")
		instance_entity.active_username = read_string(snapshot_payload, "active_username", "")
		instance_entity.is_guest_mode = read_bool(snapshot_payload, "is_guest_mode", false)
		instance_entity.active_world_reference = read_string(snapshot_payload, "active_world_reference", "")
	instance_entity.has_active_session = read_bool(
		snapshot_payload,
		"has_active_session",
		not instance_entity.active_account_id.is_empty()
	)
	instance_entity.locale_code = read_string(snapshot_payload, "locale_code", read_string(snapshot_payload, "locale", ""))
	instance_entity.known_accounts = read_array(snapshot_payload, "known_accounts")
	return instance_entity
