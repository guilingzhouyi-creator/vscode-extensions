# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_feature_toggle_canary.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 37 特性开关与灰度推送单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_feature_toggle_canary 测试契约
# ==============================================================================

## TestFeatureToggleCanaryDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 37 特性开关与灰度推送单元测试
class_name TestFeatureToggleCanaryDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 37: 工程调试热更与金丝雀灰度分流系统"

	results.append(_test_whitelist_and_percentage_bucketing())
	results.append(_test_circuit_breaker_auto_cutoff())
	results.append(_test_debug_command_injection())

	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

static func _test_whitelist_and_percentage_bucketing() -> Dictionary:
	var local_entry = FeatureToggleAggregate.FeatureFlagEntry.new(
		"FEATURE_SPATIAL_2D",
		FeatureToggleAggregate.RolloutStrategy.PERCENTAGE_CANARY,
		50, # 50% 灰度
		["ACC_DEV_01", "ACC_DEV_02"]
	)

	# 白名单账户强制命中
	var dev_hit = CanaryRolloutSolver.is_feature_enabled_for_account(local_entry, "ACC_DEV_01")

	# 普通用户确定性哈希命中测试
	var hit_count := 0
	for slot_index in range(100):
		var account_profile: Variant = "USER_TEST_%03d" % slot_index
		if CanaryRolloutSolver.is_feature_enabled_for_account(local_entry, account_profile):
			hit_count += 1

	# 50% 灰度在 100 个样本中应当在大致 40~60 之间分布
	var passed: Variant = dev_hit and (hit_count >= 30 and hit_count <= 70)
	return {
		"test": "TC-CANARY-01: 白名单强制放行与确定性哈希百分比分流",
		"passed": passed
	}

static func _test_circuit_breaker_auto_cutoff() -> Dictionary:
	var local_entry = FeatureToggleAggregate.FeatureFlagEntry.new(
		"FEATURE_EXPERIMENTAL_SHADOWS",
		FeatureToggleAggregate.RolloutStrategy.GLOBAL_ENABLED
	)

	# 连续崩溃 3 次
	CanaryRolloutSolver.report_feature_failure(local_entry, 3)
	CanaryRolloutSolver.report_feature_failure(local_entry, 3)
	var res3 = CanaryRolloutSolver.report_feature_failure(local_entry, 3)

	# 熔断后任何账户均不再启用
	var enabled_after_break = CanaryRolloutSolver.is_feature_enabled_for_account(local_entry, "ACC_ANY")

	var passed: Variant = res3.circuit_broken and local_entry.is_circuit_broken and (not enabled_after_break)
	return {
		"test": "TC-CANARY-02: 崩溃超标自动熔断降级与异常保护",
		"passed": passed
	}

static func _test_debug_command_injection() -> Dictionary:
	var manager := FeatureToggleAggregate.new()
	var res1 = FeatureDebugPipeline.apply_debug_command(manager, "SET_PERCENTAGE", "FEATURE_NEW_MAGIC", 75)
	var local_entry = manager.get_flag("FEATURE_NEW_MAGIC")

	var passed: Variant = res1.success and (local_entry != null) and (local_entry.rollout_percentage == 75) and (local_entry.strategy == FeatureToggleAggregate.RolloutStrategy.PERCENTAGE_CANARY)
	return {
		"test": "TC-CANARY-03: 开发者控制台指令动态注入与热重载",
		"passed": passed
	}
