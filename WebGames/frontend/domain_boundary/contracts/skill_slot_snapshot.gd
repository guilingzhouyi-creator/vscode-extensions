# ==============================================================================
# 模块归属: 前端领域边界层 (Frontend · Domain Boundary Contracts)
# 文件路径: res://frontend/domain_boundary/contracts/skill_slot_snapshot.gd
# 架构定位: Skill Slot Presentation Snapshot Contract
# 依赖与触发: 上游: HUD/Combat 快照注入流 | 下游: KSkillSlot, MainHUDView, CombatView
# 职责说明: 承载单个技能槽的只读展示数据（图标、消耗文案、快捷键角标、冷却时间戳与可用标记）。
# 退出语义与设计依据: 表现层零技能裁决与快照双向序列化对等原则
# ==============================================================================

## SkillSlotSnapshot：技能快捷槽位只读快照
class_name SkillSlotSnapshot
extends "res://frontend/domain_boundary/contracts/frontend_snapshot.gd"

const SCHEMA_VERSION: int = 1

var slot_index: int = 0
var skill_identifier: String = ""
var skill_name_key: String = ""
var cost_label: String = ""
var hotkey_label: String = ""
var cooldown_remaining_msec: int = 0
var cooldown_total_msec: int = 0
var is_usable: bool = true

## 将当前技能槽快照序列化为等价字典结构
func to_dictionary() -> Dictionary:
	return {
		"schema_version": SCHEMA_VERSION,
		"slot_index": slot_index,
		"skill_identifier": skill_identifier,
		"skill_name_key": skill_name_key,
		"cost_label": cost_label,
		"hotkey_label": hotkey_label,
		"cooldown_remaining_msec": cooldown_remaining_msec,
		"cooldown_total_msec": cooldown_total_msec,
		"is_usable": is_usable
	}

## 从权威快照切片反序列化为强类型 SkillSlotSnapshot
static func from_dictionary(snapshot_payload: Dictionary) -> SkillSlotSnapshot:
	var instance_entity := SkillSlotSnapshot.new()
	instance_entity.slot_index = maxi(0, read_int(snapshot_payload, "slot_index", read_int(snapshot_payload, "slot", 0)))
	instance_entity.skill_identifier = read_string(snapshot_payload, "skill_identifier", read_string(snapshot_payload, "skill_id", ""))
	instance_entity.skill_name_key = read_string(snapshot_payload, "skill_name_key", "")
	instance_entity.cost_label = read_string(snapshot_payload, "cost_label", "")
	instance_entity.hotkey_label = read_string(snapshot_payload, "hotkey_label", "")
	instance_entity.cooldown_remaining_msec = maxi(0, read_int(snapshot_payload, "cooldown_remaining_msec", 0))
	instance_entity.cooldown_total_msec = maxi(0, read_int(snapshot_payload, "cooldown_total_msec", 0))
	instance_entity.is_usable = read_bool(snapshot_payload, "is_usable", true)
	return instance_entity

## 只读计算冷却填充比例（纯显示映射，不参与权威冷却判定）
func get_cooldown_ratio() -> float:
	if cooldown_total_msec <= 0:
		return 0.0
	return clampf(float(cooldown_remaining_msec) / float(cooldown_total_msec), 0.0, 1.0)
