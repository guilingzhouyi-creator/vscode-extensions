# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/lifecycle_physiology/lifecycle_and_physiology_solver.gd
# 架构定位: Headless Discrete Solver / Numerical Calculator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/lifecycle.json | 信号: EventBus 领域广播
# 职责说明: 跨种族寿命等效换算引擎、肉身机能 SF 衰退方程与魔法资质反噬判定。 SF 公式与反噬阈值由 config/lifecycle.json 驱动。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## LifecycleAndPhysiologySolver：Headless Discrete Solver / Numerical Calculator
class_name LifecycleAndPhysiologySolver extends RefCounted

const DEFAULT_SCALE_FLOOR: float = 0.1
const DEFAULT_AGE_NORMALIZE: float = 100.0
const DEFAULT_SOMATIC_FUNCTION_CEILING: float = 100.0
const DEFAULT_DECAY_EXPONENT: float = 1.8
const DEFAULT_THRESHOLD_MANADAPTOR: int = 1
const DEFAULT_THRESHOLD_WORDSPEAKER: int = 3
const DEFAULT_THRESHOLD_AWAKENED: int = 6
const DEFAULT_THRESHOLD_HEAVENRULER: int = 9
const DEFAULT_BACKFIRE_STRESS_BASE: float = 50.0
const DEFAULT_BACKFIRE_RISK_COEFFICIENT: float = 0.20

## 0-100岁绝对标准原器寿命等效与机能衰减求解器
static func calculate_somatic_function(sheet: CharacterPhysiologySheet) -> float:
	var scale_floor: float = GameConfig.get_float(GameConfigTables.DOMAINS_LIFECYCLE, "sf_formula/scale_floor", DEFAULT_SCALE_FLOOR)
	var age_normalize: float = GameConfig.get_float(GameConfigTables.DOMAINS_LIFECYCLE, "sf_formula/age_normalize", DEFAULT_AGE_NORMALIZE)
	var max_somatic_function: float = GameConfig.get_float(GameConfigTables.DOMAINS_LIFECYCLE, "sf_formula/sf_max", DEFAULT_SOMATIC_FUNCTION_CEILING)
	var decay_exponent: float = GameConfig.get_float(GameConfigTables.DOMAINS_LIFECYCLE, "sf_formula/decay_exponent", DEFAULT_DECAY_EXPONENT)

	var safe_scale: float = max(scale_floor, sheet.lifespan_scale)
	var normalized_age: float = clamp(sheet.raw_chronological_age / safe_scale, 0.0, age_normalize)

	# SF = max_somatic_function * (1 - (NormAge / age_normalize)^decay_exponent) * HeartCore
	var age_ratio: float = normalized_age / age_normalize
	var base_somatic_function: float = max_somatic_function * (1.0 - pow(age_ratio, decay_exponent))
	var effective_somatic_function: float = max(0.0, base_somatic_function * clamp(sheet.heart_core_integrity, 0.0, 1.0))
	sheet.somatic_function = effective_somatic_function
	return effective_somatic_function

## 魔法资质反噬风险判定
static func evaluate_mana_backfire_risk(sheet: CharacterPhysiologySheet, spell_tier: int) -> float:
	var threshold: int = GameConfig.get_int(GameConfigTables.DOMAINS_LIFECYCLE, "backfire/threshold_manadaptor", DEFAULT_THRESHOLD_MANADAPTOR)
	match sheet.mana_aptitude:
		CharacterPhysiologySheet.ManaAptitude.MANA_ADAPTOR: threshold = GameConfig.get_int(GameConfigTables.DOMAINS_LIFECYCLE, "backfire/threshold_manadaptor", DEFAULT_THRESHOLD_MANADAPTOR)
		CharacterPhysiologySheet.ManaAptitude.WORD_SPEAKER: threshold = GameConfig.get_int(GameConfigTables.DOMAINS_LIFECYCLE, "backfire/threshold_wordspeaker", DEFAULT_THRESHOLD_WORDSPEAKER)
		CharacterPhysiologySheet.ManaAptitude.AWAKENED: threshold = GameConfig.get_int(GameConfigTables.DOMAINS_LIFECYCLE, "backfire/threshold_awakened", DEFAULT_THRESHOLD_AWAKENED)
		CharacterPhysiologySheet.ManaAptitude.HEAVEN_RULER: threshold = GameConfig.get_int(GameConfigTables.DOMAINS_LIFECYCLE, "backfire/threshold_heavenruler", DEFAULT_THRESHOLD_HEAVENRULER)

	if spell_tier <= threshold:
		return 0.0

	var stress_base: float = GameConfig.get_float(GameConfigTables.DOMAINS_LIFECYCLE, "backfire/stress_base", DEFAULT_BACKFIRE_STRESS_BASE)
	var risk_coefficient: float = GameConfig.get_float(GameConfigTables.DOMAINS_LIFECYCLE, "backfire/risk_coefficient", DEFAULT_BACKFIRE_RISK_COEFFICIENT)

	var excess: float = float(spell_tier - threshold)
	var stress_factor: float = (stress_base + max(0.0, sheet.mental_stress_factor)) / stress_base
	return clamp(excess * risk_coefficient * stress_factor, 0.0, 1.0)
