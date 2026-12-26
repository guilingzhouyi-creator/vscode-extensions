# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_persistence_protocol.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：领域 6 本地持久化与IPC同步 (Persistence & Protocol Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_persistence_protocol 测试契约
# ==============================================================================

## TestPersistenceDomain：单元测试：领域 6 本地持久化与IPC同步 (Persistence & Protocol Tests)
class_name TestPersistenceDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results := []
	results.append(test_save_load_roundtrip_integrity())
	results.append(test_client_prediction_reconciliation())
	results.append(test_tampered_data_json_rejected())
	results.append(test_parallel_data_field_ignored())
	results.append(test_path_traversal_save_name_rejected())
	results.append(test_atomic_write_produces_backup())
	results.append(test_save_assembler_manifest_order_roundtrip())
	results.append(test_save_version_migration_guard())
	# 新增：损坏备份恢复预检 + 版本方向闸门
	results.append(test_restore_backup_rejects_corrupt())
	results.append(test_load_version_direction_gate())

	var all_passed := true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	return { "domain": "Domain 06: 本地持久化与IPC通信", "all_passed": all_passed, "results": results }

## 执行测试断言：test_save_load_roundtrip_integrity
static func test_save_load_roundtrip_integrity() -> Dictionary:
	var payload := {
		"data": {
			"player_name": "阿尔托莉雅",
			"gold": 9999,
			"level": 50
		}
	}
	var save_outcome = SaveManager.save_game("test_persistence_unit", payload)
	var load_outcome = SaveManager.load_game("test_persistence_unit")

	var passed: Variant = save_outcome.success and load_outcome.success and (load_outcome.data.get("player_name", "") == "阿尔托莉雅")
	return { "test": "TC-PERS-01: .kalar_save 存档原子读写与哈希防篡改", "passed": passed, "sha256": save_outcome.get("sha256", "") }

## 回归守护：改写被签名的 data_json 必须被 SHA-256 校验拒绝
static func test_tampered_data_json_rejected() -> Dictionary:
	var name_first := "test_persist_tamper"
	var save_outcome = SaveManager.save_game(name_first, { "data": { "gold": 100 } })
	if not save_outcome.get("success", false):
		return { "test": "TC-PERS-03: 篡改存档数据触发完整性拒绝", "passed": false, "reason": "save failed" }

	var path := SaveManager._save_dir() + name_first + SaveManager._save_extension()
	var file := FileAccess.open(path, FileAccess.READ)
	if not file:
		return { "test": "TC-PERS-03: 篡改存档数据触发完整性拒绝", "passed": false, "reason": "cannot reopen" }
	var content := file.get_as_text()
	file.close()

	var json := JSON.new()
	json.parse(content)
	var environment: Dictionary = json.get_data()
	environment["data_json"] = JSON.stringify({ "gold": 999999999 })

	var local_entry := FileAccess.open(path, FileAccess.WRITE)
	local_entry.store_string(JSON.stringify(environment, "\t"))
	local_entry.close()

	var load_outcome = SaveManager.load_game(name_first)
	var passed: Variant = (not load_outcome.get("success", true))
	return { "test": "TC-PERS-03: 篡改存档数据触发完整性拒绝", "passed": passed, "error_code": load_outcome.get("error_code", "") }

## 回归守护：信封中平行写入的 "data" 字段必须被忽略（防校验绕过）
static func test_parallel_data_field_ignored() -> Dictionary:
	var name_second := "test_persist_bypass"
	var save_outcome = SaveManager.save_game(name_second, { "data": { "gold": 100 } })
	if not save_outcome.get("success", false):
		return { "test": "TC-PERS-04: 平行 data 字段不得绕过校验", "passed": false, "reason": "save failed" }

	var path := SaveManager._save_dir() + name_second + SaveManager._save_extension()
	var file := FileAccess.open(path, FileAccess.READ)
	if not file:
		return { "test": "TC-PERS-04: 平行 data 字段不得绕过校验", "passed": false, "reason": "cannot reopen" }
	var content := file.get_as_text()
	file.close()

	var json := JSON.new()
	json.parse(content)
	var environment: Dictionary = json.get_data()
	environment["data"] = { "gold": 999999999 }          # 注入伪造数据，signature 与 data_json 均未改动

	var local_entry := FileAccess.open(path, FileAccess.WRITE)
	local_entry.store_string(JSON.stringify(environment, "\t"))
	local_entry.close()

	var load_outcome = SaveManager.load_game(name_second)
	var loaded_gold: int = int(load_outcome.get("data", {}).get("gold", -1))
	var passed: Variant = load_outcome.get("success", false) and loaded_gold == 100
	return { "test": "TC-PERS-04: 平行 data 字段不得绕过校验", "passed": passed, "gold": loaded_gold }

## 回归守护：路径穿越型存档名必须被拒绝
static func test_path_traversal_save_name_rejected() -> Dictionary:
	var evil_names := ["../../evil", "..\\..\\evil", "a/../b", "sub/dir"]
	var all_rejected := true
	for node_entry in evil_names:
		if SaveManager.is_valid_save_name(node_entry):
			all_rejected = false
		var call_outcome = SaveManager.save_game(node_entry, { "data": {} })
		if call_outcome.get("success", false):
			all_rejected = false
	return { "test": "TC-PERS-05: 路径穿越存档名被拒绝", "passed": all_rejected }

## 回归守护：原子写必须生成 .bak 备份且不残留 .tmp
static func test_atomic_write_produces_backup() -> Dictionary:
	var name_candidate := "test_persist_atomic"
	var first = SaveManager.save_game(name_candidate, { "data": { "round": 1 } })
	if not first.get("success", false):
		return { "test": "TC-PERS-06: 原子写生成备份并可回滚", "passed": false, "reason": "first save failed" }
	var second = SaveManager.save_game(name_candidate, { "data": { "round": 2 } })
	if not second.get("success", false):
		return { "test": "TC-PERS-06: 原子写生成备份并可回滚", "passed": false, "reason": "second save failed" }

	var directory_handle := SaveManager._save_dir()
	var extension := SaveManager._save_extension()
	var has_backup := FileAccess.file_exists(directory_handle + name_candidate + extension + SaveManager._backup_suffix())
	var no_scratch := not FileAccess.file_exists(directory_handle + name_candidate + extension + SaveManager._tmp_suffix())
	var loaded = SaveManager.load_game(name_candidate)
	var local_entry: int = int(loaded.get("data", {}).get("round", -1))

	var restored = SaveManager.restore_backup(name_candidate)
	var after = SaveManager.load_game(name_candidate)
	var restored_round: int = int(after.get("data", {}).get("round", -1))

	var passed: Variant = has_backup and no_scratch and local_entry == 2 and restored.get("success", false) and restored_round == 1
	return {
		"test": "TC-PERS-06: 原子写生成备份并可回滚", "passed": passed,
		"has_backup": has_backup, "no_tmp": no_scratch, "cur_round": local_entry, "restored_round": restored_round
	}

## 回归守护：存档组装器按清单顺序组装 payload.data，并经 SaveManager 端到端落盘加载
static func test_save_assembler_manifest_order_roundtrip() -> Dictionary:
	var banner := GachaBannerAggregate.new()
	banner.current_pity_count = 77
	banner.total_lifetime_pulls = 1234
	var entry_item := ItemEntity.new()
	entry_item.item_id = "ASM_TEST_ITEM"
	entry_item.template_id = "ASM_TEST_ITEM"
	entry_item.mass_kg = 3.5

	var built := GameSaveAssembler.build_save_payload({ "gacha_wish": banner, "inventory": entry_item })

	# data 键序必须是 domains.json 领域顺序的子序列（SHA-256 字节稳定前提）
	var manifest_ids: Array = []
	for event_entry in GameConfig.get_array("infrastructure.domains", "domains", []):
		manifest_ids.append(String(event_entry.get("id", "")))
	var ordered := true
	var scan := 0
	for entry_key in built.data.keys():
		while scan < manifest_ids.size() and manifest_ids[scan] != entry_key:
			scan += 1
		if scan == manifest_ids.size():
			ordered = false
			break
		scan += 1

	var save_outcome = SaveManager.save_game("test_assembler_roundtrip", { "data": built.data })
	var load_outcome = SaveManager.load_game("test_assembler_roundtrip")
	var restored_outcome := {}
	if load_outcome.get("success", false):
		restored_outcome = GameSaveAssembler.apply_save_data(load_outcome.data, {
			"gacha_wish": Callable(GachaBannerAggregate, "deserialize"),
			"inventory": Callable(ItemEntity, "deserialize")
		})

	var local_entry: Variant = restored_outcome.get("restored", {}).get("gacha_wish", null)
	var next_ri: Variant = restored_outcome.get("restored", {}).get("inventory", null)
	var passed: Variant = built.saved.size() == 2 and built.skipped.is_empty() and ordered \
		and save_outcome.get("success", false) and load_outcome.get("success", false) and load_outcome.get("verified", false) \
		and local_entry != null and next_ri != null \
		and local_entry.current_pity_count == 77 and local_entry.total_lifetime_pulls == 1234 \
		and next_ri.item_id == "ASM_TEST_ITEM" and next_ri.mass_kg == 3.5
	return {
		"test": "TC-PERS-07: 存档组装器清单序组装与端到端读写校验", "passed": passed,
		"saved": built.saved, "ordered": ordered
	}

## 回归守护：同版直接通过；空版本严格拒绝（MISSING_SAVE_VERSION）；未知旧版无迁移链则明确拒绝；登记迁移链后可逐版迁移
static func test_save_version_migration_guard() -> Dictionary:
	var current := GameConfig.get_string("infrastructure.persistence", "format_version", "1.0.0")
	var empty_version := GameSaveAssembler.migrate_save_data({ "gold": 1 }, "")
	var same_version := GameSaveAssembler.migrate_save_data({ "gold": 1 }, current)
	var unknown_old := GameSaveAssembler.migrate_save_data({ "gold": 1 }, "0.0.1-test")
	GameSaveAssembler.register_migration("0.0.1-test", current, Callable(TestPersistenceDomain, "_fake_migrate"))
	var migrated := GameSaveAssembler.migrate_save_data({ "gold": 1 }, "0.0.1-test")
	var passed: Variant = (not empty_version.compatible and empty_version.get("error_code", "") == "MISSING_SAVE_VERSION") \
		and same_version.compatible and not unknown_old.compatible \
		and migrated.compatible and migrated.data.get("migrated", false) and migrated.data.get("gold", 0) == 1
	return {
		"test": "TC-PERS-08: 存档版本兼容校验与链式迁移", "passed": passed,
		"current": current, "unknown_error": unknown_old.get("error_code", "")
	}

## 测试专用迁移函数：标记数据已被迁移（不改原值）
static func _fake_migrate(entry_map: Dictionary) -> Dictionary:
	entry_map["migrated"] = true
	return entry_map

## 执行测试断言：test_client_prediction_reconciliation
static func test_client_prediction_reconciliation() -> Dictionary:
	var server_packet := ServerEventPacket.new()
	server_packet.server_frame_tick = 100
	server_packet.acknowledged_sequence_number = 3
	server_packet.authoritative_state = { "hp": 85.0, "ap": 2 }

	var unacked_cmds: Array = []
	for slot_index in range(1, 6): # seq 1..5, acked <= 3, 剩余 4, 5 (2条)
		var command := ClientCommandPacket.new()
		command.sequence_number = slot_index
		command.payload = { "verb": "SLASH" } # base_ap = -3
		unacked_cmds.append(command)

	var record_entry = PersistenceAndReconciliationSolver.reconcile_client_state(server_packet, unacked_cmds)
	var passed: Variant = (record_entry.remaining_unacked_count == 2) and (record_entry.reconciled_ap == 2 + (-3 * 2)) # 2 - 6 = -4
	return { "test": "TC-PERS-02: 客户端指令预测与服务器权威帧调和重放", "passed": passed, "reconciled_ap": record_entry.reconciled_ap }

## L6：restore_backup 恢复前可解析性预检——截断/损坏 .bak 拒绝覆盖正档（Inv-DF-4）
static func test_restore_backup_rejects_corrupt() -> Dictionary:
	var save_name := "PERS_BAK_CORRUPT_DF4"
	var extension := GameConfig.get_string("infrastructure.persistence", "save_extension", ".kalar_save")
	var bak_suffix := GameConfig.get_string("infrastructure.persistence", "atomic_write/backup_suffix", ".bak")
	var directory_handle := GameConfig.get_string("infrastructure.persistence", "save_dir", "user://saves/")
	var bak_path := directory_handle + save_name + extension + bak_suffix

	SaveManager.save_game(save_name, { "data": { "hp": 1 } }) # 首存
	SaveManager.save_game(save_name, { "data": { "hp": 2 } }) # 次存生成 .bak
	# 用截断垃圾覆盖 .bak
	var world_entry := FileAccess.open(bak_path, FileAccess.WRITE)
	world_entry.store_string("{ \"data_json\": 截断未闭合")
	world_entry.flush()
	world_entry.close()

	var call_outcome = SaveManager.restore_backup(save_name)
	var corrupt_passed: Variant = (not call_outcome.success) and call_outcome.error_code == "BACKUP_CORRUPT"
	# 正档未被坏备份覆盖、仍可加载
	var still = SaveManager.load_game(save_name)
	var intact_passed = still.success and still.get("data", {}).get("hp", 0) == 2
	var passed: Variant = corrupt_passed and intact_passed
	return { "test": "TC-PERS-08: 恢复前预检拒坏备份（L6：损坏 .bak 不覆盖正档）", "passed": passed }

## L6：load_game format_version 方向闸门——未来版本存档拒绝直通（VERSION_TOO_NEW）
static func test_load_version_direction_gate() -> Dictionary:
	var save_name := "PERS_VERSION_GATE_DF4"
	var extension := GameConfig.get_string("infrastructure.persistence", "save_extension", ".kalar_save")
	var path := GameConfig.get_string("infrastructure.persistence", "save_dir", "user://saves/") + save_name + extension

	SaveManager.save_game(save_name, { "data": { "hp": 10 } })
	var file_entry := FileAccess.open(path, FileAccess.READ)
	var content := file_entry.get_as_text()
	file_entry.close()
	var json := JSON.new()
	json.parse(content)
	var environment: Dictionary = json.get_data()
	environment["format_version"] = "99.0.0" # 未来版本（签名只覆盖 data_json，闸门在哈希校验前独立生效）
	var world_entry := FileAccess.open(path, FileAccess.WRITE)
	world_entry.store_string(JSON.stringify(environment))
	world_entry.flush()
	world_entry.close()

	var call_outcome = SaveManager.load_game(save_name)
	var passed: Variant = (not call_outcome.success) and call_outcome.error_code == "VERSION_TOO_NEW"
	return { "test": "TC-PERS-09: 版本方向闸门（L6：未来版本存档 VERSION_TOO_NEW 拒绝）", "passed": passed }
