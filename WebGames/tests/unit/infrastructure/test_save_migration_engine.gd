# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_save_migration_engine.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 验证历史无签名旧档严格拦截、整档迁移链、断链安全回滚、 迁移后校验失败拦截与域级独立迁移（TC-SV-06 ~ TC-SV-11）。
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：存档迁移引擎与回滚机制 (Save Migration Engine Tests)
# ==============================================================================

## TestSaveMigrationEngine：验证历史无签名旧档严格拦截、整档迁移链、断链安全回滚、 迁移后校验失败拦截与域级独立迁移（TC-SV-06 ~ TC-S
class_name TestSaveMigrationEngine extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array = []
	results.append(test_legacy_save_fallback_compatibility())
	results.append(test_full_save_migration_chain())
	results.append(test_migration_broken_path_rollback())
	results.append(test_post_migration_validation_failure())
	results.append(test_domain_level_independent_migration())
	results.append(test_migration_traceability_steps())
	# TC-SM-09：UID 单向迁移判定器
	results.append(test_legacy_uid_audit_detector())

	var all_passed: bool = true
	for case_outcome in results:
		if not bool(case_outcome.get("passed", false)):
			all_passed = false
			break
	return {
		"domain": "存档版本迁移引擎与一致性回滚",
		"all_passed": all_passed,
		"results": results
	}

## TC-SV-06: 历史无签名 legacy 存档严格拦截（向前兼容无向后包袱）
static func test_legacy_save_fallback_compatibility() -> Dictionary:
	var legacy_slot := "test_legacy_save"
	var save_directory: String = SaveManager._save_dir()
	SaveManager.ensure_save_directory()
	var file_path := save_directory + legacy_slot + SaveManager._save_extension()

	# 手动构造仅含 "data" 的历史旧版存档文件（无 signature_sha256 与 data_json）
	var legacy_envelope := {
		"format_version": "1.0.0",
		"data": {
			"gold": 500,
			"hero_name": "阿尔托莉雅"
		}
	}
	var file_entry := FileAccess.open(file_path, FileAccess.WRITE)
	if file_entry == null:
		return { "test": "TC-SV-06: 历史无签名 legacy 存档严格拦截", "passed": false, "reason": "write_fail" }
	file_entry.store_string(JSON.stringify(legacy_envelope))
	file_entry.close()

	var load_outcome := SaveDataAccessLayer.load_game(legacy_slot)
	var success := bool(load_outcome.get("success", false))
	var error_code: String = str(load_outcome.get("error_code", ""))

	# 预期：严格阻断（success=false），错误码为 INVALID_ENVELOPE
	var passed := (not success) and (error_code == "INVALID_ENVELOPE")
	return {
		"test": "TC-SV-06: 历史无签名 legacy 存档严格拦截断言",
		"passed": passed,
		"success": success,
		"error_code": error_code
	}

## TC-SV-07: 整档迁移链逐级演进（Inv-SV-4/7）
static func test_full_save_migration_chain() -> Dictionary:
	SaveMigrationEngine.reset_for_tests()
	# 注册模拟历史版本迁移：0.8.0 -> 0.9.0 -> 1.0.0
	GameSaveAssembler.register_migration("0.8.0", "0.9.0", func(entry_map: Dictionary) -> Dictionary:
		var copy := entry_map.duplicate(true)
		if not copy.has("account"):
			copy["account"] = {}
		copy["account"]["version_upgraded_to_090"] = true
		return copy
	)
	GameSaveAssembler.register_migration("0.9.0", "1.0.0", func(next_entry_map: Dictionary) -> Dictionary:
		var copy := next_entry_map.duplicate(true)
		if not copy.has("account"):
			copy["account"] = {}
		copy["account"]["version_upgraded_to_100"] = true
		return copy
	)

	var old_data := { "account": { "id": "acc_mig" } }
	var action_outcome := SaveMigrationEngine.migrate(old_data, "0.8.0")
	var success: bool = bool(action_outcome.get("success", false))
	var payload_map: Dictionary = action_outcome.get("data", {})
	var account_profile: Dictionary = payload_map.get("account", {})
	var step1_applied: bool = bool(account_profile.get("version_upgraded_to_090", false))
	var step2_applied: bool = bool(account_profile.get("version_upgraded_to_100", false))

	var passed := success and step1_applied and step2_applied
	return {
		"test": "TC-SV-07: 整档迁移链逐级演进与数据状态转换断言",
		"passed": passed,
		"success": success,
		"step1_applied": step1_applied,
		"step2_applied": step2_applied
	}

## TC-SV-08: 迁移断链回滚（Inv-SV-7）
static func test_migration_broken_path_rollback() -> Dictionary:
	var old_data := { "account": { "id": "acc_broken" } }
	var empty_result := SaveMigrationEngine.migrate(old_data, "")
	var empty_rejected: bool = (not bool(empty_result.get("success", true))) and String(empty_result.get("error_code", "")) == "MISSING_SAVE_VERSION"
	# 请求迁移未注册的无路径版本 0.5.0
	var action_outcome := SaveMigrationEngine.migrate(old_data, "0.5.0")
	var success: bool = bool(action_outcome.get("success", false))
	var error_code: String = String(action_outcome.get("error_code", ""))

	# 预期：返回 MIGRATION_PATH_BROKEN，原数据未被修改
	var passed := empty_rejected and not success and error_code == "MIGRATION_PATH_BROKEN"
	return {
		"test": "TC-SV-08: 迁移路径断裂拦截与原档安全回滚断言",
		"passed": passed,
		"error_code": error_code
	}

## TC-SV-09: 迁移后校验失败拦截（Inv-SV-7）
static func test_post_migration_validation_failure() -> Dictionary:
	# 构造会导致校验失败的迁移步骤（注入致命类型错误）
	GameSaveAssembler.register_migration("0.7.0", "1.0.0", func(entry_map: Dictionary) -> Dictionary:
		var copy := entry_map.duplicate(true)
		# 强制把已知字典域改为非法的不可强转类型
		copy["inventory"] = 123456
		return copy
	)

	var old_data := { "inventory": {} }
	var action_outcome := SaveMigrationEngine.migrate(old_data, "0.7.0")
	# 经过 sanitize 清洗或阻断，绝不允许原始整型 123456 透传保留至输出载荷
	var success: bool = bool(action_outcome.get("success", false))
	var out_data: Dictionary = action_outcome.get("data", {}) if action_outcome.get("data", {}) is Dictionary else {}
	var inv_value: Variant = out_data.get("inventory", null)
	var passed := (inv_value is Dictionary) or (not success)
	return {
		"test": "TC-SV-09: 迁移后数据校验清洗与格式守卫断言",
		"passed": passed
	}

## TC-SV-10: 域级独立迁移（Inv-SV-4）
static func test_domain_level_independent_migration() -> Dictionary:
	SaveMigrationEngine.reset_for_tests()
	# 注册 inventory 域版本 1 -> 2 的迁移
	SaveMigrationEngine.register_domain_migration("inventory", 1, 2, func(payload_map: Dictionary) -> Dictionary:
		var copy := payload_map.duplicate(true)
		copy["inventory_domain_v2_flag"] = true
		return copy
	)

	var domain_data := { "owner_account_id": "player_v1" }
	# 动态设置 inventory 合同版本为 2
	var contract: Variant = SaveDataAccessLayer.get_contract("inventory")
	var previous_version: int = int(contract.domain_version) if contract != null else 1
	if contract != null:
		contract.domain_version = 2

	var mig_outcome := SaveMigrationEngine.migrate_domain("inventory", domain_data, 1)
	var success := bool(mig_outcome.get("success", false))
	var result_data: Dictionary = mig_outcome.get("data", {})
	var flag_passed := bool(result_data.get("inventory_domain_v2_flag", false))

	# 还原版本
	if contract != null:
		contract.domain_version = previous_version

	var passed := success and flag_passed
	return {
		"test": "TC-SV-10: 域级独立迁移（Domain Version 独立演进）断言",
		"passed": passed,
		"success": success,
		"flag_ok": flag_passed
	}

## TC-SV-11: 迁移步骤可追踪性留痕（Inv-SV-7）
static func test_migration_traceability_steps() -> Dictionary:
	var old_data := { "account": { "id": "acc_trace" } }
	var action_outcome := SaveMigrationEngine.migrate(old_data, "0.8.0")
	var steps: Array = action_outcome.get("steps", [])

	var passed := not steps.is_empty() and steps.has("0.8.0")
	return {
		"test": "TC-SV-11: 迁移执行轨迹可追踪性与步骤留痕断言",
		"passed": passed,
		"steps": steps
	}


## UID 单轨迁移判定器——LGC_ 计数/零计数判定/只读性。
static func test_legacy_uid_audit_detector() -> Dictionary:
	var payload_legacy := {
		"inventory": {"storage_payloads": [
			{"item_uid": "LGC_0001", "template_id": "HERB_A"},
			{"item_uid": "LGC_0002", "template_id": "HERB_B"},
			{"item_uid": "UID_a1b2c3", "template_id": "HERB_C"},
		]},
		"meta": {"save_version": "1.0.0"}
	}
	var report_legacy := GameSaveAssembler.audit_legacy_uid(payload_legacy)
	var nonzero_passed: bool = int(report_legacy.get("total_instances", -1)) == 3 		and int(report_legacy.get("legacy_uid_count", -1)) == 2 		and bool(report_legacy.get("migration_complete", true)) == false 		and (report_legacy.get("legacy_samples", []) as Array).size() == 2
	var payload_clean := {"inventory": {"storage_payloads": [{"item_uid": "UID_x1y2z3", "template_id": "HERB_A"}]}}
	var report_clean := GameSaveAssembler.audit_legacy_uid(payload_clean)
	var zero_passed: bool = int(report_clean.get("legacy_uid_count", -1)) == 0 		and bool(report_clean.get("migration_complete", false)) == true
	var payload_snapshot := str(payload_legacy)
	GameSaveAssembler.audit_legacy_uid(payload_legacy)
	var readonly_passed: bool = str(payload_legacy) == payload_snapshot
	var passed := nonzero_passed and zero_passed and readonly_passed
	return {
		"test": "TC-SM-09: UID 迁移判定器（LGC_ 计数/零计数判定/只读性）",
		"passed": passed,
		"legacy_uid_count": report_legacy.get("legacy_uid_count"),
		"total_instances": report_legacy.get("total_instances")
	}
