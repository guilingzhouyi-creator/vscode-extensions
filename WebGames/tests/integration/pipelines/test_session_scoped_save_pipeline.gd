# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_session_scoped_save_pipeline.gd
# 架构定位: Integration Test Pipeline / Scoped Save Isolation
# 依赖与触发: 上游: TestRegistry | 下游: SaveDataAccessLayer、SaveManager
# 职责说明: 验证共享逻辑档位的不同账号与世界使用独立物理档。
# 退出语义与设计依据: 返回断言字典，遵循会话档位归属契约。
# ==============================================================================
## 会话档位持久化隔离测试。
extends TestCase

## 运行档位隔离套件。
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = [_test_same_logical_slot_stays_isolated()]
	return TestCase.pack_results("账号与世界档位持久化隔离", results)

## 写回两个同名逻辑槽并独立读回，确认另一个世界的槽位也有独立键。
static func _test_same_logical_slot_stays_isolated() -> Dictionary:
	TestFullChainBackendHelper.setup_env()
	var fixture_scope := str(Time.get_ticks_usec())
	var mode_index := WorldGatewayModel.GameMode.SINGLE_PLAYER
	var first_slot := SaveDataAccessLayer.scoped_slot_name("ACC_A_" + fixture_scope, mode_index, "WORLD_A", "SLOT_01")
	var second_slot := SaveDataAccessLayer.scoped_slot_name("ACC_B_" + fixture_scope, mode_index, "WORLD_A", "SLOT_01")
	var other_world_slot := SaveDataAccessLayer.scoped_slot_name("ACC_A_" + fixture_scope, mode_index, "WORLD_B", "SLOT_01")
	var first_write := SaveDataAccessLayer.save_game(first_slot, {"data": {"character_info": {"id": "CHAR_A"}}})
	var second_write := SaveDataAccessLayer.save_game(second_slot, {"data": {"character_info": {"id": "CHAR_B"}}})
	var first_read := SaveDataAccessLayer.load_game(first_slot)
	var second_read := SaveDataAccessLayer.load_game(second_slot)
	TestFullChainBackendHelper.teardown_env()
	var is_isolated: bool = first_slot != second_slot and first_slot != other_world_slot
	is_isolated = is_isolated and bool(first_write.get("success", false)) and bool(second_write.get("success", false))
	is_isolated = is_isolated and _get_character_id(first_read) == "CHAR_A" and _get_character_id(second_read) == "CHAR_B"
	return TestCase.make_result("TC-CHAIN-17: 双账号同名逻辑槽独立持久化", is_isolated)

## 返回已读回档案中的角色标识。
static func _get_character_id(load_outcome: Dictionary) -> String:
	if not bool(load_outcome.get("success", false)):
		return ""
	var domains: Dictionary = load_outcome.get("data", {})
	var character_info: Dictionary = domains.get("character_info", {})
	return str(character_info.get("id", ""))
