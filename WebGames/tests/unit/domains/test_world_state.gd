# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_world_state.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：角色死亡与世界连续性及账号权限体系
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_world_state 测试契约
# ==============================================================================

## TestWorldStateDomain：单元测试：角色死亡与世界连续性及账号权限体系
class_name TestWorldStateDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array[Dictionary] = []
	results.append(test_death_clears_character_only())
	results.append(test_world_continues_after_death())
	results.append(test_no_character_inheritance())
	results.append(test_recombination_stub_off())
	results.append(test_recombination_stub_on())
	results.append(test_entitlement_gate())
	results.append(test_entitlement_seal())
	results.append(test_death_idempotent())
	results.append(test_fallen_slot_rebindable())
	results.append(test_history_fragments_bounded())
	results.append(test_world_time_day_advances())
	results.append(test_seal_order_independent())
	results.append(test_recombination_config_override())
	results.append(test_world_ref_persists())

	var all_passed: bool = true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	return {"domain": "角色死亡与世界连续性及权限体系", "all_passed": all_passed, "results": results}

## 执行测试断言：test_death_clears_character_only
static func test_death_clears_character_only() -> Dictionary:
	var account_profile := AccountProfile.new()
	var contract_envelope := SaveSlotDTO.new()
	contract_envelope.slot_id = "SLOT_01"
	contract_envelope.character_name = "死者A"
	var profile := CharacterProfile.new()
	profile.attributes = {"STR": 10}
	profile.inventory = {"iron_sword": 1}
	profile.personal_quest_progress = {"q1": 50}
	contract_envelope.attach_character_profile(profile)
	account_profile.bind_character_to_slot("SLOT_01", contract_envelope)
	var world := WorldInstance.new("WORLD_01")
	world.world_state = {"resource": 5}
	var call_outcome := CharacterDeathSolver.handle_character_death(account_profile, "SLOT_01", world)
	var passed: bool = call_outcome.success and call_outcome.cleared_keys.size() == 3 and profile.is_fresh() and contract_envelope.is_fallen
	return {"test": "TC-WS-01: 死亡仅精确清理角色本体白名单", "passed": passed}

## 执行测试断言：test_world_continues_after_death
static func test_world_continues_after_death() -> Dictionary:
	var account_profile := AccountProfile.new()
	var contract_envelope := SaveSlotDTO.new()
	contract_envelope.slot_id = "SLOT_01"
	contract_envelope.character_name = "死者B"
	var profile := CharacterProfile.new()
	profile.inventory = {"dagger": 1}
	contract_envelope.attach_character_profile(profile)
	account_profile.bind_character_to_slot("SLOT_01", contract_envelope)
	var world := WorldInstance.new("WORLD_01")
	world.world_time = {"tick": 10}
	world.world_state = {"resource": 5}
	var tick_before: int = int(world.world_time["tick"])
	var _death_outcome := CharacterDeathSolver.handle_character_death(account_profile, "SLOT_01", world)
	var passed: bool = int(world.world_time["tick"]) > tick_before and world.world_state.get("resource") == 5 and world.history_fragments.size() == 1
	return {"test": "TC-WS-02: 死亡世界时间继续+状态保留+历史片段只增", "passed": passed}

## 执行测试断言：test_no_character_inheritance
static func test_no_character_inheritance() -> Dictionary:
	var fresh := CharacterDeathSolver.spawn_fresh_character("SLOT_02", "新角色")
	var passed: bool = fresh.is_fresh() and fresh.character_id == "SLOT_02" and fresh.attributes.is_empty() and fresh.inventory.is_empty()
	return {"test": "TC-WS-03: 新角色零继承死亡角色完整状态", "passed": passed}

## 执行测试断言：test_recombination_stub_off
static func test_recombination_stub_off() -> Dictionary:
	var template: Dictionary = GameConfig.get_dict("domains.world", "default_template", {"world_id": "WORLD_DEFAULT"})
	var call_outcome := WorldRecombinationStub.generate_new_world(template, [ {"history_fragments": [ {"event": "war"}]}])
	var passed: bool = not WorldRecombinationStub.continuity_enabled() and call_outcome.mode == "DEFAULT_ONLY" and call_outcome.world.get("world_id") == template.get("world_id")
	return {"test": "TC-WS-04: 多世界连续性开关关闭 → 仅默认世界", "passed": passed}

## 执行测试断言：test_recombination_stub_on
static func test_recombination_stub_on() -> Dictionary:
	var template: Dictionary = {"world_id": "WORLD_DEFAULT", "region_mana_density": 1.0}
	var forced := WorldRecombinationStub.generate_new_world(template, [ {"history_fragments": [ {"event": "war"}, {"event": "plague"}]}], {"enabled": true})
	var passed: bool = forced.mode == "RECOMBINED_STUB" and forced.fragments_count == 2 and forced.world.get("sources").size() == 2 and String(forced.world.get("world_id")).ends_with("_GEN_F2")
	return {"test": "TC-WS-05: 重组预留（config 覆盖开启 → RECOMBINED_STUB + 片段数派生 world_id）", "passed": passed}

## 执行测试断言：test_entitlement_gate
static func test_entitlement_gate() -> Dictionary:
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_WS_08"
	var granted := EntitlementService.add_entitlement(account_profile, "offline")
	var has_passed := EntitlementService.has_entitlement(account_profile, "offline")
	var has_missing := not EntitlementService.has_entitlement(account_profile, "online")
	var removed := EntitlementService.remove_entitlement(account_profile, "offline")
	var passed: bool = granted and has_passed and has_missing and removed and not EntitlementService.has_entitlement(account_profile, "offline")
	return {"test": "TC-WS-06: 权限字段可扩展且统一鉴权入口分责", "passed": passed}

## 执行测试断言：test_entitlement_seal
static func test_entitlement_seal() -> Dictionary:
	# 安全规范：密封密钥经环境供给（生产缺失即失败关闭）——测试显式注入受控测试密钥
	OS.set_environment("KALAR_ENTITLEMENT_KEY", "test-seal-key-v1")
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_SEAL"
	EntitlementService.add_entitlement(account_profile, "offline")
	EntitlementService.add_entitlement(account_profile, "online")
	var seal := EntitlementService.seal_entitlements(account_profile)
	var passed_same := EntitlementService.verify_seal(account_profile, seal)
	var tampered := AccountProfile.new()
	tampered.account_id = "ACC_SEAL"
	tampered.entitlements = ["online", "offline", "hacked"]
	var fail_tamper := not EntitlementService.verify_seal(tampered, seal)
	var passed: bool = passed_same and fail_tamper
	return {"test": "TC-WS-07: 权限指纹安全存储（篡改本地无效）", "passed": passed}

## 执行测试断言：test_death_idempotent
static func test_death_idempotent() -> Dictionary:
	var account_profile := AccountProfile.new()
	var contract_envelope := SaveSlotDTO.new()
	contract_envelope.slot_id = "SLOT_01"
	contract_envelope.character_name = "死者幂等"
	var profile := CharacterProfile.new()
	profile.inventory = {"x": 1}
	contract_envelope.attach_character_profile(profile)
	account_profile.bind_character_to_slot("SLOT_01", contract_envelope)
	var world := WorldInstance.new("WORLD_01")
	var first := CharacterDeathSolver.handle_character_death(account_profile, "SLOT_01", world)
	var second := CharacterDeathSolver.handle_character_death(account_profile, "SLOT_01", world)
	var passed: bool = first.success and second.error_code == "ALREADY_FALLEN" and world.history_fragments.size() == 1
	return {"test": "TC-WS-08: 重复死亡幂等拒绝且不重复追加历史", "passed": passed}

## 执行测试断言：test_fallen_slot_rebindable
static func test_fallen_slot_rebindable() -> Dictionary:
	var account_profile := AccountProfile.new()
	var contract_envelope := SaveSlotDTO.new()
	contract_envelope.slot_id = "SLOT_01"
	contract_envelope.character_name = "旧角色"
	var profile := CharacterProfile.new()
	profile.attributes = {"STR": 99}
	contract_envelope.attach_character_profile(profile)
	account_profile.bind_character_to_slot("SLOT_01", contract_envelope)
	CharacterDeathSolver.handle_character_death(account_profile, "SLOT_01", null)
	var rebind := AccountSlotBindingSolver.create_character_in_slot(account_profile, "SLOT_01", "新角色")
	var new_dto: SaveSlotDTO = account_profile.get_summary_by_slot("SLOT_01")
	var passed: bool = rebind.success and new_dto != null and not new_dto.is_fallen and new_dto.character_name == "新角色" and new_dto.character_profile == null
	return {"test": "TC-WS-09: fallen 槽位可重挂新角色（零继承，slot_id 稳定）", "passed": passed}

## 执行测试断言：test_history_fragments_bounded
static func test_history_fragments_bounded() -> Dictionary:
	var world := WorldInstance.new("W_BOUND")
	for slot_index in range(80):
		world.append_history_fragment({"event": slot_index})
	var passed: bool = world.history_fragments.size() <= 64 and int(world.history_fragments[0]["event"]) == 80 - 64
	return {"test": "TC-WS-10: 历史片段有界回收（上限 64，弹最旧）", "passed": passed}

## 执行测试断言：test_world_time_day_advances
static func test_world_time_day_advances() -> Dictionary:
	var world := WorldInstance.new("W_DAY")
	world.advance_world_time(1)
	var tick1: int = int(world.world_time["tick"])
	var day1: int = int(world.world_time["day"])
	world.advance_world_time(19)
	var passed: bool = tick1 == 1 and int(world.world_time["tick"]) == 20 and day1 == 1 and int(world.world_time["day"]) == 2
	return {"test": "TC-WS-11: 世界时间 tick 单调 + 每 20 tick 联动 day", "passed": passed}

## 执行测试断言：test_seal_order_independent
static func test_seal_order_independent() -> Dictionary:
	var account_first := AccountProfile.new()
	account_first.account_id = "ACC_ORDER"
	account_first.entitlements = ["offline", "online"]
	var account_second := AccountProfile.new()
	account_second.account_id = "ACC_ORDER"
	account_second.entitlements = ["online", "offline"]
	var seal_first := EntitlementService.seal_entitlements(account_first)
	var passed: bool = seal_first == EntitlementService.seal_entitlements(account_second) and EntitlementService.verify_seal(account_second, seal_first)
	return {"test": "TC-WS-12: 权限指纹顺序无关（同集合不同顺序校验通过）", "passed": passed}

## 执行测试断言：test_recombination_config_override
static func test_recombination_config_override() -> Dictionary:
	var empty_outcome := WorldRecombinationStub.generate_new_world({}, [], {"enabled": false})
	var passed: bool = empty_outcome.success and not empty_outcome.world.is_empty() and empty_outcome.mode == "DEFAULT_ONLY" and String(empty_outcome.world.get("world_id", "")).is_empty() == false
	return {"test": "TC-WS-13: 空模板回退官方默认世界模板", "passed": passed}

## 执行测试断言：test_world_ref_persists
static func test_world_ref_persists() -> Dictionary:
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_WORLD_REF"
	var call_outcome := AccountSlotBindingSolver.create_character_in_slot(account_profile, "SLOT_01", "世界引用角色")
	var reference_passed: String = call_outcome.get("world_state_ref", "")
	var passed: bool = call_outcome.success and reference_passed == account_profile.world_state_ref and not reference_passed.is_empty()
	return {"test": "TC-WS-14: 世界引用沿用（开关关闭不新建独立世界）", "passed": passed}
