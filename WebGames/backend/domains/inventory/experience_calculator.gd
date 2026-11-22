# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/inventory/experience_calculator.gd
# 架构定位: Domain Logic Component
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/inventory.json | 信号: EventBus 领域广播
# 职责说明: 对数经历阶位 R 计算与神经记忆半衰期遗忘模型。 公式系数由 config/domains/inventory.json 的 formula 段驱动。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## ExperienceCalculator：Domain Logic Component
class_name ExperienceCalculator extends RefCounted

# ==============================================================================
# 一、多维经历阶位计算
# ==============================================================================

const DEFAULT_ALPHA_REP: float = 2.5
const DEFAULT_BETA_GROWTH: float = 1.8
const DEFAULT_GAMMA_AGE: float = 1.2
const DEFAULT_DELTA_MASTERY: float = 0.05
const DEFAULT_AGE_NORMALIZE: float = 100.0
const DEFAULT_FORGET_BASE_RATE: float = 0.05
const DEFAULT_INT_COEFFICIENT: float = 0.1
const DEFAULT_ZERO_FLOAT: float = 0.0
const DEFAULT_UNIT_FLOAT: float = 1.0

## 计算多维经历综合位格阶位 R
## R = floor(alpha * ln(1 + Rep) + beta * (Age/MaxLife)^gamma * Expl + delta * sum(Mastery))
static func evaluate_experience_rank(
	reputation: float,
	normalized_age: float,
	exploration_index: float,
	skill_mastery_sum: float
) -> int:
	var alpha := GameConfig.get_float(GameConfigTables.DOMAINS_INVENTORY, "formula/alpha_rep", DEFAULT_ALPHA_REP)
	var beta := GameConfig.get_float(GameConfigTables.DOMAINS_INVENTORY, "formula/beta_growth", DEFAULT_BETA_GROWTH)
	var gamma := GameConfig.get_float(GameConfigTables.DOMAINS_INVENTORY, "formula/gamma_age", DEFAULT_GAMMA_AGE)
	var delta := GameConfig.get_float(GameConfigTables.DOMAINS_INVENTORY, "formula/delta_mastery", DEFAULT_DELTA_MASTERY)
	var age_normalize := GameConfig.get_float(GameConfigTables.DOMAINS_INVENTORY, "formula/age_normalize", DEFAULT_AGE_NORMALIZE)

	var safe_reputation: float = maxf(DEFAULT_ZERO_FLOAT, reputation)
	var reputation_term: float = alpha * log(DEFAULT_UNIT_FLOAT + safe_reputation)
	var age_ratio: float = clampf(normalized_age / age_normalize, DEFAULT_ZERO_FLOAT, DEFAULT_UNIT_FLOAT)
	var growth_term: float = beta * pow(age_ratio, gamma) * maxf(DEFAULT_ZERO_FLOAT, exploration_index)
	var mastery_term: float = delta * maxf(DEFAULT_ZERO_FLOAT, skill_mastery_sum)
	return int(floor(reputation_term + growth_term + mastery_term))

# ==============================================================================
# 二、记忆半衰期遗忘模型
# ==============================================================================

## 神经记忆与动作熟练度半衰期遗忘模型
## lambda_decay = forget_base / max(1.0, INT * int_coefficient)
## M(t) = M0 * exp(-lambda_decay * elapsed_days)
static func calculate_memory_decay(initial_mastery: float, elapsed_days: float, intelligence_stat: float) -> float:
	var forget_base := GameConfig.get_float(GameConfigTables.DOMAINS_INVENTORY, "formula/forget_base_rate", DEFAULT_FORGET_BASE_RATE)
	var intelligence_coefficient := GameConfig.get_float(GameConfigTables.DOMAINS_INVENTORY, "formula/int_coefficient", DEFAULT_INT_COEFFICIENT)

	var safe_intelligence: float = maxf(DEFAULT_UNIT_FLOAT, intelligence_stat * intelligence_coefficient)
	var lambda_decay: float = forget_base / safe_intelligence
	var safe_days: float = maxf(DEFAULT_ZERO_FLOAT, elapsed_days)
	return maxf(DEFAULT_ZERO_FLOAT, initial_mastery * exp(-lambda_decay * safe_days))
