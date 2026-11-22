# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_event_extractor.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：通用组合事件提取器 (Composite Event Extractor Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_event_extractor 测试契约
# ==============================================================================

## TestEventExtractorDomain：单元测试：通用组合事件提取器 (Composite Event Extractor Tests)
class_name TestEventExtractorDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_group_compose())
	results.append(test_materialize_floor_equivalence())
	results.append(test_rule_driven_and_raw_fallback())
	results.append(test_uid_isolation_and_idempotency())
	# 新增：组合键分隔符碰撞消除
	results.append(test_composite_key_no_separator_collision())

	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	return {
		"domain": "Domain 45: 通用组合事件提取器（分组/组合/物化/投影）",
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

## 执行测试断言：test_group_compose
static func test_group_compose() -> Dictionary:
	var library := AccountItemLibrary.new("ACC_001")
	var catalog := ItemLoaderPipeline.build_catalog_from_config()
	var batch := [
		{
			"account_id": "ACC_001", "event_type": "item.granted",
			"canonical_id": "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD", "quantity": 2,
			"transaction_id": "TX_CDKEY_1", "currency_delta": { "gold": 500 },
			"meta": { "rule_id": "rule_cdkey_redeem" }
		},
		{
			"account_id": "ACC_001", "event_type": "item.granted",
			"canonical_id": "KALAR:CONSUM:ALCHEMY:POTION_MANA", "quantity": 1,
			"transaction_id": "TX_CDKEY_1",
			"meta": { "rule_id": "rule_cdkey_redeem" }
		}
	]
	var call_outcome = CompositeEventExtractor.extract(batch, { "ACC_001": library }, {}, catalog)

	# 一事务一组合事件：composed_count == 1；两条物品流全部物化
	var composed_passed = call_outcome.success and (int(call_outcome.composed_count) == 1) and (int(call_outcome.materialized_flows) == 2)
	# 物化落树：两件物品各自 current 正确
	var first_state = ItemStatisticsSolver.query_account_item_stats(library, "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD")
	var second_state = ItemStatisticsSolver.query_account_item_stats(library, "KALAR:CONSUM:ALCHEMY:POTION_MANA")
	var tree_passed = first_state.found and (int(first_state.stats["current_quantity"]) == 2) \
		and second_state.found and (int(second_state.stats["current_quantity"]) == 1)
	# 组合投影：货币增量折叠进组合事件
	var proj: Array = call_outcome.projections
	var proj_passed = (proj.size() == 1) and (int(proj[0].currency_delta.get("gold", 0)) == 500) \
		and (int(proj[0].item_flow_count) == 2)

	var passed: Variant = composed_passed and tree_passed and proj_passed
	return {
		"test": "TC-EXT-01: 分组组合正确性（一事务一组合事件，货币增量折叠）",
		"passed": passed
	}

## 执行测试断言：test_materialize_floor_equivalence
static func test_materialize_floor_equivalence() -> Dictionary:
	var library := AccountItemLibrary.new("ACC_002")
	var catalog := ItemLoaderPipeline.build_catalog_from_config()
	# 预置当前持有 2
	ItemStatisticsSolver.record_item_event(library, ItemStatisticsSolver.EVENT_ITEM_GRANTED, "KALAR:CONSUM:ALCHEMY:POTION_MANA", 2, catalog)
	# 组合批次：销毁 5 → 触底钳制实际 2（与逐条落账等价）
	var batch := [
		{
			"account_id": "ACC_002", "event_type": "item.destroyed",
			"canonical_id": "KALAR:CONSUM:ALCHEMY:POTION_MANA", "quantity": 5,
			"transaction_id": "TX_DISPOSAL_1",
			"meta": { "rule_id": "rule_disposal" }
		}
	]
	var call_outcome = CompositeEventExtractor.extract(batch, { "ACC_002": library }, {}, catalog)
	var stats = ItemStatisticsSolver.query_account_item_stats(library, "KALAR:CONSUM:ALCHEMY:POTION_MANA")
	var passed: Variant = call_outcome.success \
		and (int(stats.stats["current_quantity"]) == 0) \
		and (int(stats.stats["total_destroyed"]) == 5) \
		and (call_outcome.clamped_flows.size() == 1) \
		and (int(call_outcome.clamped_flows[0].requested) == 5) and (int(call_outcome.clamped_flows[0].actual) == 2)
	return {
		"test": "TC-EXT-02: 物化落树含减量下限（组合路径与逐条落账等价、钳制返回）",
		"passed": passed
	}

## 执行测试断言：test_rule_driven_and_raw_fallback
static func test_rule_driven_and_raw_fallback() -> Dictionary:
	# 规则驱动：自定义规则表的 composite_event 名决定遥测事件名（零硬编码）
	var custom_rules := {
		"grouping_rules": [
			{
				"rule_id": "rule_custom", "source_event": "item.granted",
				"group_key": "transaction_id", "composite_event": "transaction.custom_test", "projection": ""
			}
		],
		"projections": {}
	}
	var library := AccountItemLibrary.new("ACC_003")
	var catalog := ItemLoaderPipeline.build_catalog_from_config()
	var telemetry := TelemetrySidecarEngine.new()
	var batch := [
		{
			"account_id": "ACC_003", "event_type": "item.granted",
			"canonical_id": "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD", "quantity": 1,
			"transaction_id": "TX_CUSTOM_1",
			"meta": { "rule_id": "rule_custom" }
		}
	]
	var call_outcome = CompositeEventExtractor.extract(batch, { "ACC_003": library }, custom_rules, catalog, telemetry)
	var evts = telemetry.flush_events_batch()
	var rule_passed = call_outcome.success and (int(call_outcome.composed_count) == 1) \
		and (evts.size() == 1) and (evts[0].event_name == "transaction.custom_test")

	# 空键守卫：无 transaction_id 事件不组合、逐条落账（不吞没）
	var lib2 := AccountItemLibrary.new("ACC_004")
	var batch_raw := [
		{
			"account_id": "ACC_004", "event_type": "item.granted",
			"canonical_id": "KALAR:CONSUM:ALCHEMY:POTION_MANA", "quantity": 1,
			"transaction_id": ""
		}
	]
	var outcome_raw = CompositeEventExtractor.extract(batch_raw, { "ACC_004": lib2 }, custom_rules, catalog)
	var text_sample = ItemStatisticsSolver.query_account_item_stats(lib2, "KALAR:CONSUM:ALCHEMY:POTION_MANA")
	var raw_passed: Variant = (int(outcome_raw.raw_materialized_count) == 1) and text_sample.found \
		and (int(text_sample.stats["current_quantity"]) == 1)

	var passed: Variant = rule_passed and raw_passed
	return {
		"test": "TC-EXT-03: 规则驱动无硬编码 + 空键守卫逐条落账",
		"passed": passed
	}

## 执行测试断言：test_uid_isolation_and_idempotency
static func test_uid_isolation_and_idempotency() -> Dictionary:
	var library_first := AccountItemLibrary.new("ACC_A")
	var library_second := AccountItemLibrary.new("ACC_B")
	var catalog := ItemLoaderPipeline.build_catalog_from_config()
	var batch := [
		{
			"account_id": "ACC_A", "event_type": "item.granted",
			"canonical_id": "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD", "quantity": 2,
			"transaction_id": "TX_SHARED_1",
			"meta": { "rule_id": "rule_cdkey_redeem" }
		},
		{
			"account_id": "ACC_B", "event_type": "item.granted",
			"canonical_id": "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD", "quantity": 3,
			"transaction_id": "TX_SHARED_1",
			"meta": { "rule_id": "rule_cdkey_redeem" }
		}
	]
	var libraries := { "ACC_A": library_first, "ACC_B": library_second }
	var call_outcome = CompositeEventExtractor.extract(batch, libraries, {}, catalog)
	var first_operand = ItemStatisticsSolver.query_account_item_stats(library_first, "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD")
	var second_operand = ItemStatisticsSolver.query_account_item_stats(library_second, "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD")
	# UID 隔离：同事务键不同账号各自独立落账
	var iso_passed: Variant = (int(first_operand.stats["current_quantity"]) == 2) and (int(second_operand.stats["current_quantity"]) == 3) \
		and (int(call_outcome.composed_count) == 2)
	# RBAC 门禁：全局聚合需 GAME_MASTER
	var denied = ItemStatisticsSolver.query_global_item_stats([library_first, library_second], "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD", 0)
	var allowed = ItemStatisticsSolver.query_global_item_stats([library_first, library_second], "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD", AdminPermissionAggregate.AdminLevel.LEVEL_GAME_MASTER)
	var gate_passed: Variant = (not denied.success) and (denied.error_code == "STATS_GLOBAL_FORBIDDEN") \
		and allowed.success and (int(allowed.agg["current_quantity"]) == 5) \
		and (int(allowed.agg["account_count"]) == 2)
	# 幂等：processed_keys 共享后重复提取全部跳过
	var processed := {}
	CompositeEventExtractor.extract(batch, libraries, {}, catalog, null, processed)
	var res2 = CompositeEventExtractor.extract(batch, libraries, {}, catalog, null, processed)
	var idem_passed: Variant = (int(res2.composed_count) == 0) and (res2.skipped_keys.size() == 2)

	var passed: Variant = iso_passed and gate_passed and idem_passed
	return {
		"test": "TC-EXT-04: UID 隔离 + RBAC 门禁 + 幂等（processed_keys 跳过）",
		"passed": passed
	}

## 执行测试断言：test_composite_key_no_separator_collision
static func test_composite_key_no_separator_collision() -> Dictionary:
	# 长度前缀组合键消除 "|" 拼接碰撞：
	# 区分 account="A|B"+txn="TX" 与 account="A"+txn="B|TX"，防止跨账号并组污染
	var library_first := AccountItemLibrary.new("A|B")
	var library_second := AccountItemLibrary.new("A")
	var catalog := ItemLoaderPipeline.build_catalog_from_config()
	var batch := [
		{
			"account_id": "A|B", "event_type": "item.granted",
			"canonical_id": "KALAR:CONSUM:ALCHEMY:POTION_MANA", "quantity": 1,
			"transaction_id": "TX", "meta": { "rule_id": "rule_test" }
		},
		{
			"account_id": "A", "event_type": "item.granted",
			"canonical_id": "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD", "quantity": 1,
			"transaction_id": "B|TX", "meta": { "rule_id": "rule_test" }
		}
	]
	var call_outcome = CompositeEventExtractor.extract(batch, { "A|B": library_first, "A": library_second }, {}, catalog)
	var passed: Variant = call_outcome.success and int(call_outcome.composed_count) == 2
	return { "test": "TC-EXT-05: 组合键长度前缀编码（消除竖线分隔符碰撞）", "passed": passed }
