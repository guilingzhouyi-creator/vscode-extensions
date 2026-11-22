# ==============================================================================
# 模块归属: 前端领域边界层 (Frontend · Domain Boundary Contracts)
# 文件路径: res://frontend/domain_boundary/contracts/result_settlement_snapshot.gd
# 架构定位: Combat Victory/Defeat & Character Death Settlement Snapshot Contract
# 依赖与触发: 上游: RealCombatService, CharacterDeathSolver 边界适配 | 下游: ResultSettlementView
# 职责说明: 承载战斗胜负或角色阵亡/转生结算的全部只读权威字段，前端零惩罚与掉率重算。
# 退出语义与设计依据: 表现层零业务计算与快照双向序列化对等原则
# ==============================================================================

## ResultSettlementSnapshot：战斗与死亡转生结算只读快照
class_name ResultSettlementSnapshot
extends "res://frontend/domain_boundary/contracts/frontend_snapshot.gd"

const SCHEMA_VERSION: int = 1
const OUTCOME_VICTORY: String = "VICTORY"
const OUTCOME_DEFEAT: String = "DEFEAT"
const OUTCOME_DEATH: String = "DEATH"

var outcome_type: String = OUTCOME_VICTORY
var title_key: String = ""
var summary_key: String = ""
var reward_gold: int = 0
var reward_experience: int = 0
var elapsed_seconds: int = 0
var mvp_name: String = ""
var reward_items: Array = []
var penalty_entries: Array = []
var respawn_options: Array = []
var can_reincarnate: bool = false

## 将当前结算快照序列化为等价字典结构
func to_dictionary() -> Dictionary:
	return {
		"schema_version": SCHEMA_VERSION,
		"outcome_type": outcome_type,
		"title_key": title_key,
		"summary_key": summary_key,
		"reward_gold": reward_gold,
		"reward_experience": reward_experience,
		"elapsed_seconds": elapsed_seconds,
		"mvp_name": mvp_name,
		"reward_items": reward_items.duplicate(true),
		"penalty_entries": penalty_entries.duplicate(true),
		"respawn_options": respawn_options.duplicate(true),
		"can_reincarnate": can_reincarnate
	}

## 从后端结算字典反序列化为强类型 ResultSettlementSnapshot
static func from_dictionary(snapshot_payload: Dictionary) -> ResultSettlementSnapshot:
	var instance_entity := ResultSettlementSnapshot.new()
	instance_entity.outcome_type = read_string(snapshot_payload, "outcome_type", OUTCOME_VICTORY)
	instance_entity.title_key = read_string(snapshot_payload, "title_key", "")
	instance_entity.summary_key = read_string(snapshot_payload, "summary_key", "")
	instance_entity.reward_gold = maxi(0, read_int(snapshot_payload, "reward_gold", 0))
	instance_entity.reward_experience = maxi(0, read_int(snapshot_payload, "reward_experience", 0))
	instance_entity.elapsed_seconds = maxi(0, read_int(snapshot_payload, "elapsed_seconds", 0))
	instance_entity.mvp_name = read_string(snapshot_payload, "mvp_name", "")
	instance_entity.reward_items = read_array(snapshot_payload, "reward_items")
	instance_entity.penalty_entries = read_array(snapshot_payload, "penalty_entries")
	instance_entity.respawn_options = read_array(snapshot_payload, "respawn_options")
	instance_entity.can_reincarnate = read_bool(snapshot_payload, "can_reincarnate", false)
	return instance_entity
