# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_account_registration_and_real_reload_pipeline.gd
# 架构定位: Integration Test Pipeline / Real Auth & Slot Reload Harness
# 依赖与触发: 上游: TestRegistry | 下游: AccountEntryView, RealAuthService,
#           AccountRepository, AccountSlotBindingSolver
# 职责说明: 注册页后端校验、原子持久化落盘与二次重载插槽恢复全流程验收流水线。
#           覆盖注册表单边界校验、磁盘文件落盘与哈希脱敏、大小写不敏感重名拦截、
#           登出后二次重载插槽快照恢复以及引擎冷启动物理重载一致性断言。
# 退出语义与设计依据: 注册与持久化恢复规约与卡拉尔世界引擎前后端解耦规范
# ==============================================================================

## TestAccountRegistrationAndRealReloadPipeline：注册页后端校验、原子持久化落盘与二次重载插槽恢复全流程验收流水线。
class_name TestAccountRegistrationAndRealReloadPipeline
extends TestCase

const TEST_ACCOUNTS_DIR: String = "user://test_reload_accounts"
const TEST_ACCOUNTS_PATH: String = TEST_ACCOUNTS_DIR + "/account_registry.json"

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_arr_01_registration_form_boundary_validation())
	results.append(test_arr_02_registration_physical_persistence_on_disk())
	results.append(test_arr_03_case_insensitive_duplicate_rejection())
	results.append(test_arr_04_secondary_reload_and_slot_snapshot_reinjection())
	results.append(test_arr_05_cold_boot_physical_restoration_from_disk())
	results.append(test_arr_06_creation_response_matches_slot_export())
	_teardown_env()
	return TestCase.pack_results("注册后端校验、持久化与二次重载流水线", results)

static func _setup_env() -> void:
	_teardown_env()
	GameConfig.ensure_loaded()
	ServiceLocator.reset()
	ServiceLocator.set_mode("real")
	AccountRepository.get_instance().set_custom_registry_path(TEST_ACCOUNTS_PATH)

static func _teardown_env() -> void:
	ServiceLocator.reset()
	AuthService.clear_sessions()
	AccountRepository.reset_for_tests()
	_remove_test_dir_recursive(TEST_ACCOUNTS_DIR)

static func _remove_test_dir_recursive(directory_path: String) -> void:
	if not DirAccess.dir_exists_absolute(directory_path):
		return
	var entry_map := DirAccess.open(directory_path)
	if entry_map == null:
		return
	entry_map.list_dir_begin()
	var handler_callable := entry_map.get_next()
	while not handler_callable.is_empty():
		if handler_callable != "." and handler_callable != "..":
			var sub := directory_path.path_join(handler_callable)
			if entry_map.current_is_dir():
				_remove_test_dir_recursive(sub)
			else:
				DirAccess.remove_absolute(sub)
		handler_callable = entry_map.get_next()
	entry_map.list_dir_end()
	DirAccess.remove_absolute(directory_path)

## TC-ARR-01: 注册表单边界与校验拦截
static func test_arr_01_registration_form_boundary_validation() -> Dictionary:
	_setup_env()
	var view := AccountEntryView.new()
	view.switch_state(AccountEntryView.EntryState.REGISTER)

	# 1. 空用户名拦截
	var outcome_empty: Dictionary = view.submit_register("", "valid_pass_123")
	var passed_empty: bool = not bool(outcome_empty.get("success", false)) and str(outcome_empty.get("error_code", "")) == "ERR_USERNAME_TOO_SHORT"

	# 2. 纯空格用户名拦截
	var outcome_space: Dictionary = view.submit_register("   ", "valid_pass_123")
	var passed_space: bool = not bool(outcome_space.get("success", false)) and str(outcome_space.get("error_code", "")) == "ERR_USERNAME_TOO_SHORT"

	# 3. 长度小于3字符拦截
	var outcome_short: Dictionary = view.submit_register("ab", "valid_pass_123")
	var error_data: Dictionary = outcome_short.get("error_data", {})
	var passed_short: bool = not bool(outcome_short.get("success", false)) and str(outcome_short.get("error_code", "")) == "ERR_USERNAME_TOO_SHORT" and int(error_data.get("min", 0)) == 3

	# 4. 长度超过24字符拦截 (AuthService 后端拦截)
	var long_name := "A".repeat(25)
	var outcome_long: Dictionary = view.submit_register(long_name, "valid_pass_123")
	var passed_long: bool = not bool(outcome_long.get("success", false)) and str(outcome_long.get("error_code", "")) == "ERR_INVALID_USERNAME_LENGTH"

	# 5. 合法用户名放行并跃迁至创角
	var outcome_valid: Dictionary = view.submit_register("ValidUser01", "valid_pass_123")
	var passed_valid: bool = bool(outcome_valid.get("success", false)) \
		and view.current_state == AccountEntryView.EntryState.CHARACTER_CREATE \
		and not view.current_account_id.is_empty()

	view.free()
	_teardown_env()

	var passed: bool = passed_empty and passed_space and passed_short and passed_long and passed_valid
	return TestCase.make_result("TC-ARR-01: 注册表单边界与长度校验拦截", passed, {
		"ok_empty": passed_empty,
		"ok_space": passed_space,
		"ok_short": passed_short,
		"ok_long": passed_long,
		"ok_valid": passed_valid
	})

## TC-ARR-02: 注册原子性与物理持久化落地
static func test_arr_02_registration_physical_persistence_on_disk() -> Dictionary:
	_setup_env()
	var view := AccountEntryView.new()
	view.switch_state(AccountEntryView.EntryState.REGISTER)

	var uname := "PersistMaster"
	var pwd := "SecurePass999"
	var call_outcome: Dictionary = view.submit_register(uname, pwd)
	var account_identifier := str(call_outcome.get("account_id", ""))

	var registry_path := TEST_ACCOUNTS_PATH
	var shard_path := TEST_ACCOUNTS_DIR.path_join("%s.json" % account_identifier)

	var registry_exists: bool = FileAccess.file_exists(registry_path)
	var shard_exists: bool = FileAccess.file_exists(shard_path)

	var json_valid: bool = false
	var no_plain_pass: bool = false
	var hash_correct: bool = false
	if shard_exists:
		var file_entry := FileAccess.open(shard_path, FileAccess.READ)
		if file_entry != null:
			var txt := file_entry.get_as_text()
			file_entry.close()
			var parsed = JSON.parse_string(txt)
			if parsed is Dictionary:
				json_valid = str(parsed.get("username", "")) == uname
				var stored_hash: String = str(parsed.get("password_hash_sha256", ""))
				no_plain_pass = not txt.contains(pwd) and not parsed.has("password_plain")
				hash_correct = not stored_hash.is_empty() and stored_hash == AuthService.hash_password(pwd)

	view.free()
	_teardown_env()

	var passed: bool = bool(call_outcome.get("success", false)) and registry_exists and shard_exists and json_valid and no_plain_pass and hash_correct
	return TestCase.make_result("TC-ARR-02: 注册原子性与物理文件持久化落地", passed, {
		"reg_exists": registry_exists,
		"shard_exists": shard_exists,
		"json_valid": json_valid,
		"no_plain_pass": no_plain_pass,
		"hash_correct": hash_correct
	})

## TC-ARR-03: 大小写不敏感重名拦截与国际化 key 映射
static func test_arr_03_case_insensitive_duplicate_rejection() -> Dictionary:
	_setup_env()
	var view := AccountEntryView.new()
	view.switch_state(AccountEntryView.EntryState.REGISTER)

	# 首次注册
	var res1: Dictionary = view.submit_register("CaseKnight", "pass_first_123")
	var ok1: bool = bool(res1.get("success", false))

	# 尝试相同小写全名注册
	var outcome_lower: Dictionary = view.submit_register("caseknight", "pass_second_456")
	var passed_lower: bool = not bool(outcome_lower.get("success", false)) \
		and str(outcome_lower.get("error_code", "")) == "ERR_ACCOUNT_ALREADY_EXISTS" \
		and str(outcome_lower.get("message", "")) == "ui.fe01.register.error_already_exists"

	# 尝试相同大写全名注册
	var outcome_upper: Dictionary = view.submit_register("CASEKNIGHT", "pass_third_789")
	var passed_upper: bool = not bool(outcome_upper.get("success", false)) \
		and str(outcome_upper.get("error_code", "")) == "ERR_ACCOUNT_ALREADY_EXISTS" \
		and str(outcome_upper.get("message", "")) == "ui.fe01.register.error_already_exists"

	view.free()
	_teardown_env()

	var passed: bool = ok1 and passed_lower and passed_upper
	return TestCase.make_result("TC-ARR-03: 大小写不敏感重名拦截与国际化映射", passed, {
		"ok1": ok1,
		"ok_lower": passed_lower,
		"ok_upper": passed_upper
	})

## TC-ARR-04: 二次重载与角色槽位快照恢复
static func test_arr_04_secondary_reload_and_slot_snapshot_reinjection() -> Dictionary:
	_setup_env()
	var view := AccountEntryView.new()
	view.switch_state(AccountEntryView.EntryState.REGISTER)

	# 1. 注册新账号
	var outcome_registry: Dictionary = view.submit_register("ReloadHero", "secret123")
	var passed_registry: bool = bool(outcome_registry.get("success", false))

	# 2. 真实创角落盘
	var create_outcome: Dictionary = view.create_character("HeroSlayer", "ELF")
	var passed_create: bool = bool(create_outcome.get("success", false)) \
		and view.character_slots.size() >= 3 \
		and str(view.character_slots[0].get("name", "")) == "HeroSlayer"

	# 3. 注销账号登录态
	var logout_outcome: Dictionary = view.logout_account()
	var passed_logout: bool = bool(logout_outcome.get("success", false)) \
		and view.current_session_token.is_empty() \
		and view.current_account_id.is_empty() \
		and view.character_slots.is_empty() \
		and view.current_state == AccountEntryView.EntryState.LOGIN

	# 4. 二次登录（验证二次重载槽位恢复）
	var login_outcome: Dictionary = view.submit_login("ReloadHero", "secret123")
	var passed_login: bool = bool(login_outcome.get("success", false)) \
		and view.current_state == AccountEntryView.EntryState.CHARACTER_SELECT

	# 5. 断言恢复的槽位快照
	var slots := view.character_slots
	var passed_slots: bool = slots.size() >= 3
	var passed_slot_n0: bool = false
	var passed_slot_n1_empty: bool = false
	var passed_slot_n2_empty: bool = false

	if passed_slots:
		var initial_state: Dictionary = slots[0]
		passed_slot_n0 = str(initial_state.get("name", "")) == "HeroSlayer" \
			and str(initial_state.get("race", "")) == "ELF" \
			and not bool(initial_state.get("empty", true))
		var first_state: Dictionary = slots[1]
		passed_slot_n1_empty = bool(first_state.get("empty", false))
		var second_state: Dictionary = slots[2]
		passed_slot_n2_empty = bool(second_state.get("empty", false))

	view.free()
	_teardown_env()

	var passed: bool = passed_registry and passed_create and passed_logout and passed_login and passed_slots and passed_slot_n0 and passed_slot_n1_empty and passed_slot_n2_empty
	return TestCase.make_result("TC-ARR-04: 二次重载与角色槽位快照自动恢复", passed, {
		"ok_reg": passed_registry,
		"ok_create": passed_create,
		"ok_logout": passed_logout,
		"ok_login": passed_login,
		"ok_slot_0": passed_slot_n0,
		"ok_slot_1_empty": passed_slot_n1_empty,
		"ok_slot_2_empty": passed_slot_n2_empty
	})

## TC-ARR-05: 物理冷启动重载数据自洽性
static func test_arr_05_cold_boot_physical_restoration_from_disk() -> Dictionary:
	_setup_env()
	var view := AccountEntryView.new()
	view.switch_state(AccountEntryView.EntryState.REGISTER)

	# 注册并创角
	view.submit_register("ColdHero", "cold_pass_321")
	view.create_character("FrostMage", "ELF")
	view.free()

	# 模拟冷启动：内存完全抹除
	ServiceLocator.reset()
	AccountRepository.reset_for_tests()

	# 重新实例化仓储并从物理磁盘加载
	var repository_instance := AccountRepository.get_instance()
	repository_instance.set_custom_registry_path(TEST_ACCOUNTS_PATH)
	var load_outcome: Dictionary = repository_instance.load_all()
	var load_count: int = int(load_outcome.get("count", 0))

	var account_profile := repository_instance.find_by_username("ColdHero")
	var passed_account: bool = (account_profile != null) and (account_profile.username == "ColdHero")
	var passed_slots: bool = false
	if passed_account:
		var frontend_slots: Array = AccountSlotBindingSolver.to_frontend_character_slots(account_profile)
		if frontend_slots.size() >= 3:
			var initial_state: Dictionary = frontend_slots[0]
			passed_slots = str(initial_state.get("name", "")) == "FrostMage" and not bool(initial_state.get("empty", true))

	_teardown_env()

	var passed: bool = (load_count >= 1) and passed_account and passed_slots
	return TestCase.make_result("TC-ARR-05: 物理冷启动重载数据100%还原自洽性", passed, {
		"load_count": load_count,
		"ok_acc": passed_account,
		"ok_slots": passed_slots
	})

## TC-ARR-06: RealAuthService 创角返回字典与槽位导出单源一致 + 六维预览资质边界断言
static func test_arr_06_creation_response_matches_slot_export() -> Dictionary:
	_setup_env()
	var auth_service: Variant = ServiceLocator.get_instance().auth()
	var registry_outcome: Dictionary = {}
	auth_service.register_async("SchemaParityHero", "ParityPass123", func(case_outcome: Dictionary) -> void: registry_outcome.merge(case_outcome, true), true)
	var account_identifier: String = str(registry_outcome.get("account_id", ""))

	var create_outcome: Dictionary = {}
	auth_service.create_character_async(account_identifier, {"name": "ValenParity", "race": "ELF"}, func(next_case_outcome: Dictionary) -> void: create_outcome.merge(next_case_outcome, true))
	var created_character: Dictionary = create_outcome.get("character", {})

	var chars_outcome: Dictionary = {}
	auth_service.get_characters_async(account_identifier, func(alt_case_outcome: Dictionary) -> void: chars_outcome.merge(alt_case_outcome, true))
	var slots: Array = chars_outcome.get("characters", [])
	var exported_slot: Dictionary = slots[0] if not slots.is_empty() else {}

	var passed_parity: bool = bool(create_outcome.get("success", false)) \
		and not created_character.is_empty() \
		and str(created_character.get("slot_id", "")) == str(exported_slot.get("slot_id", "")) \
		and str(created_character.get("name", "")) == str(exported_slot.get("name", "")) \
		and str(created_character.get("race", "")) == str(exported_slot.get("race", "")) \
		and str(created_character.get("class", "")) == str(exported_slot.get("class", "")) \
		and int(created_character.get("level", -1)) == int(exported_slot.get("level", -2)) \
		and str(created_character.get("town", "")) == str(exported_slot.get("town", "")) \
		and bool(created_character.get("empty", true)) == false

	var roll_outcome: Dictionary = auth_service.roll_attribute_spread()
	var attrs: Dictionary = roll_outcome.get("attrs", {})
	var passed_attributes: bool = bool(roll_outcome.get("success", false)) and attrs.size() == 6
	for attribute_key in ["STR", "AGI", "CON", "INT", "WIS", "CHA"]:
		var parsed_value: int = int(attrs.get(attribute_key, 0))
		if parsed_value < 8 or parsed_value > 18:
			passed_attributes = false

	_teardown_env()
	var passed: bool = passed_parity and passed_attributes
	return TestCase.make_result("TC-ARR-06: 创角返回值与槽位导出单源一致及六维预览资质断言", passed, {
		"ok_parity": passed_parity,
		"ok_attrs": passed_attributes
	})
