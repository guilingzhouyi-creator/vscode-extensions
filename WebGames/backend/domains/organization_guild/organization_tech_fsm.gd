# ==============================================================================
# 模块归属: 业务领域层 (Domains · 剧情、任务与社交集群 (Narrative & Social))
# 文件路径: res://backend/domains/organization_guild/organization_tech_fsm.gd
# 架构定位: Domain FSM / Lifecycle Session Engine
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: world_navigation | 配置:
# config/domains/organization_guild.json | 信号: EventBus 领域广播
# 职责说明: 管理公会驻地科技升级、消耗金库资源并为全体成员计算被动光环增益
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## OrganizationTechFSM：Domain FSM / Lifecycle Session Engine
class_name OrganizationTechFSM
extends RefCounted

const FACILITY_ALCHEMY_LAB: String = "ALCHEMY_LAB"
const FACILITY_BLACKSMITH_FORGE: String = "BLACKSMITH_FORGE"
const FACILITY_TACTICAL_TRAINING: String = "TACTICAL_TRAINING"

## 科技升级：UPGRADE_TECH 权限/金库资源校验后升级设施等级并扣费
static func upgrade_facility(
	organization: OrganizationAggregate,
	operator_account_id: String,
	facility_key: String
) -> Dictionary:
	# 1. 校验操作者的科技升级权限
	if not OrganizationGovernanceSolver.can_perform_action(organization, operator_account_id, "UPGRADE_TECH"):
		return {
			"success": false,
			"error_code": "PERMISSION_DENIED",
			"error_message": _msg("tech_permission_denied")
		}

	# 2. 计算当前等级对应的金币与魔晶升级费用并校验金库余额
	var current_level: int = organization.tech_levels.get(facility_key, 1)
	var gold_per_level: int = GameConfig.get_int("domains.organization_guild", "tech/upgrade_cost_gold_per_level", 500)
	var crystals_per_level: int = GameConfig.get_int("domains.organization_guild", "tech/upgrade_cost_crystals_per_level", 10)
	var required_gold: int = current_level * gold_per_level
	var required_crystals: int = current_level * crystals_per_level

	if organization.treasury_gold_coins < required_gold or organization.treasury_mana_crystals < required_crystals:
		return {
			"success": false,
			"error_code": "INSUFFICIENT_FUNDS",
			"error_message": GameConfig.msg_fmt("organization_guild", "tech_funds_insufficient", {
				"gold": required_gold,
				"crystals": required_crystals
			})
		}

	# 3. 扣减金库资源并递增设施科技等级
	organization.treasury_gold_coins -= required_gold
	organization.treasury_mana_crystals -= required_crystals
	organization.tech_levels[facility_key] = current_level + 1

	return {
		"success": true,
		"facility_key": facility_key,
		"new_level": current_level + 1
	}

## 公会科技被动光环计算（炼金/锻造/战术三设施按等级线性增益）
static func calculate_guild_buff_modifiers(organization: OrganizationAggregate) -> Dictionary:
	var alchemy_level: int = organization.tech_levels.get(FACILITY_ALCHEMY_LAB, 1)
	var forge_level: int = organization.tech_levels.get(FACILITY_BLACKSMITH_FORGE, 1)
	var training_level: int = organization.tech_levels.get(FACILITY_TACTICAL_TRAINING, 1)

	var potion_ratio: float = GameConfig.get_float("domains.organization_guild", "tech/potion_recovery_bonus_ratio_per_level", 0.05)
	var durability_ratio: float = GameConfig.get_float("domains.organization_guild", "tech/durability_loss_reduction_per_level", 0.04)
	var experience_ratio: float = GameConfig.get_float("domains.organization_guild", "tech/combat_exp_gain_ratio_per_level", 0.03)

	return {
		"potion_recovery_bonus_ratio": alchemy_level * potion_ratio,
		"equipment_durability_loss_reduction": forge_level * durability_ratio,
		"combat_exp_gain_ratio": training_level * experience_ratio
	}

# ==============================================================================
# 配置读取
# ==============================================================================

## 读取组织公会领域本地化提示文案
static func _msg(key: String) -> String:
	return GameConfig.msg("organization_guild", key)
