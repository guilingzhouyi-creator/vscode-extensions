# ==============================================================================
# 模块归属: 前端领域边界层 (Frontend · Domain Boundary Contracts)
# 文件路径: res://frontend/domain_boundary/contracts/esc_menu_state_snapshot.gd
# 架构定位: ESC Menu State Snapshot Contract
# 依赖与触发: 上游: RealEscMenuService, MockEscMenuService | 下游: KEscMenuModal, MainHUDSubpanels
# 职责说明: 承载后端 ESC 菜单可用性、存档安全就绪度与暂停开关的只读快照载体。
# 退出语义与设计依据: 表现层零业务判断与快照双向序列化对等原则
# ==============================================================================

## EscMenuStateSnapshot：ESC 暂停菜单权威状态快照
class_name EscMenuStateSnapshot
extends "res://frontend/domain_boundary/contracts/frontend_snapshot.gd"

const SCHEMA_VERSION: int = 1

var can_save: bool = false
var is_dirty: bool = false
var is_paused: bool = false
var is_ready: bool = true
var readiness_reason_key: String = ""
var allowed_actions: Array[String] = []

## 将当前 ESC 菜单快照序列化为与 from_dictionary 对等的字典结构
func to_dictionary() -> Dictionary:
	return {
		"schema_version": SCHEMA_VERSION,
		"can_save": can_save,
		"is_dirty": is_dirty,
		"is_paused": is_paused,
		"is_ready": is_ready,
		"readiness_reason_key": readiness_reason_key,
		"allowed_actions": allowed_actions.duplicate()
	}

## 从后端回执或状态字典反序列化为强类型 EscMenuStateSnapshot
static func from_dictionary(snapshot_payload: Dictionary) -> EscMenuStateSnapshot:
	var instance_entity := EscMenuStateSnapshot.new()
	instance_entity.can_save = read_bool(snapshot_payload, "can_save", false)
	instance_entity.is_dirty = read_bool(snapshot_payload, "is_dirty", false)
	instance_entity.is_paused = read_bool(snapshot_payload, "is_paused", false)
	instance_entity.is_ready = read_bool(snapshot_payload, "is_ready", true)
	instance_entity.readiness_reason_key = read_string(snapshot_payload, "readiness_reason_key", "")
	var raw_actions: Array = read_array(snapshot_payload, "allowed_actions")
	for action_entry in raw_actions:
		var action_text := str(action_entry).strip_edges()
		if not action_text.is_empty():
			instance_entity.allowed_actions.append(action_text)
	return instance_entity

## 查询指定动作是否存在于后端签发的允许动作名单中
func is_action_allowed(action_name: String) -> bool:
	return action_name in allowed_actions
