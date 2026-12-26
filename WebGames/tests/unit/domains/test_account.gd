# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_account.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：领域 14 账户身份与多存档槽位管理 (Account Domain Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_account 测试契约
# ==============================================================================

## TestAccountDomain：单元测试：领域 14 账户身份与多存档槽位管理 (Account Domain Tests)
class_name TestAccountDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array = []
	results.append(test_guest_account_creation())
	results.append(test_save_slot_isolation())
	results.append(test_local_auth_authentication())
	results.append(test_slot_binding_and_next_available())
	results.append(test_device_fingerprint_mismatch())
	results.append(test_character_creation_in_slot())
	results.append(test_entitlements_round_trip())
	results.append(test_entitlements_seal_tamper())
	# 会话有界化：过期优先清理（TC-ACC-SESSION-01）
	results.append(test_session_cap_pruning())
	# TC-ACC-09：单向加盐口令鉴权与反序列化默认值重设
	results.append(test_salt_single_track_authentication())

	var all_passed: bool = true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	return {"domain": "Domain 14: 账户身份与多存档槽位", "all_passed": all_passed, "results": results}

## 执行测试断言：test_guest_account_creation
static func test_guest_account_creation() -> Dictionary:
	var account_profile := AuthService.create_guest_account("DEVICE_TEST_FP")
	var passed: bool = account_profile.is_guest_mode and (account_profile.local_device_fingerprint == "DEVICE_TEST_FP")
	return {"test": "TC-ACC-01: 游客离线账户创建与设备指纹绑定", "passed": passed}

## 执行测试断言：test_save_slot_isolation
static func test_save_slot_isolation() -> Dictionary:
	var account_profile := AccountProfile.new()
	var slot1 := SaveSlotDTO.new()
	slot1.slot_id = "SLOT_01"
	slot1.character_name = "战士艾伦"
	slot1.is_permadeath_mode = false

	var slot2 := SaveSlotDTO.new()
	slot2.slot_id = "SLOT_02"
	slot2.character_name = "法师甘道夫"
	slot2.is_permadeath_mode = true

	account_profile.add_slot_summary(slot1)
	account_profile.add_slot_summary(slot2)

	var passed: bool = (account_profile.get_summary_by_slot("SLOT_01").character_name == "战士艾伦") and account_profile.get_summary_by_slot("SLOT_02").is_permadeath_mode
	return {"test": "TC-ACC-02: 多角色插槽元数据独立隔离与死斗标记", "passed": passed}

## 执行测试断言：test_local_auth_authentication
static func test_local_auth_authentication() -> Dictionary:
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_001"
	account_profile.username = "Arthur"
	account_profile.password_hash_sha256 = AuthService.hash_password("Excalibur123")

	var auth_passed := AuthService.authenticate_local("Arthur", "Excalibur123", account_profile)
	var auth_fail := AuthService.authenticate_local("Arthur", "WrongPass", account_profile)
	var passed: bool = auth_passed.success and (not auth_fail.success) and (auth_passed.token != "")
	return {"test": "TC-ACC-03: 本地加盐哈希鉴权与会话Token签发", "passed": passed}

## 执行测试断言：test_slot_binding_and_next_available
static func test_slot_binding_and_next_available() -> Dictionary:
	var account_profile := AccountProfile.new()
	var dto1 := SaveSlotDTO.new()
	dto1.character_name = "游侠A"
	var res1 := account_profile.bind_character_to_slot("SLOT_01", dto1)
	var next_id := account_profile.get_next_available_slot_id()
	var occupied := account_profile.is_slot_occupied("SLOT_01")
	var empty_check := account_profile.get_summary_by_slot("") == null
	var passed: bool = res1.success and next_id == "SLOT_02" and occupied and empty_check and account_profile.active_slot_id == "SLOT_01"
	return {"test": "TC-ACC-04: 槽位绑定幂等与空槽推算", "passed": passed}

## 执行测试断言：test_device_fingerprint_mismatch
static func test_device_fingerprint_mismatch() -> Dictionary:
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_002"
	account_profile.username = "Lancelot"
	account_profile.password_hash_sha256 = AuthService.hash_password("Camelot123")
	account_profile.local_device_fingerprint = "FP_A"
	var passed_same := AuthService.authenticate_local("Lancelot", "Camelot123", account_profile, "FP_A")
	var fail_diff := AuthService.authenticate_local("Lancelot", "Camelot123", account_profile, "FP_B")
	var ttl_passed := AuthService.is_token_valid(int(Time.get_unix_time_from_system()) - 100)
	var ttl_expired := not AuthService.is_token_valid(int(Time.get_unix_time_from_system()) - 90000)
	var passed: bool = passed_same.success and not fail_diff.success and ttl_passed and ttl_expired
	return {"test": "TC-ACC-05: 设备指纹强校验与Token时效", "passed": passed}

## 执行测试断言：test_entitlements_round_trip
static func test_entitlements_round_trip() -> Dictionary:
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_ROUND"
	account_profile.entitlements.append("TIER_PREMIUM")
	account_profile.entitlements.append("SEASON_2026")
	var restored := AccountProfile.deserialize(account_profile.serialize())
	var passed: bool = restored != null \
		and restored.entitlements.has("TIER_PREMIUM") \
		and restored.entitlements.has("SEASON_2026") \
		and restored.entitlements.size() == 2
	return {"test": "TC-ACC-07: entitlements 非空序列化往返（类型化数组兼容）", "passed": passed}

## 执行测试断言：test_entitlements_seal_tamper
static func test_entitlements_seal_tamper() -> Dictionary:
	# 密封密钥经环境供给——测试显式注入受控测试密钥（缺钥或删封条均失败关闭）
	var previous_key := OS.get_environment("KALAR_ENTITLEMENT_KEY")
	OS.set_environment("KALAR_ENTITLEMENT_KEY", "test-seal-key-v1")
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_SEAL"
	account_profile.entitlements.append("TIER_PREMIUM")
	var saved := account_profile.serialize()
	# 篡改存档：追加未授权资格 -> 密封重算不符 -> 权限回退空（fail-safe）
	var tampered := saved.duplicate(true)
	tampered["entitlements"] = ["TIER_PREMIUM", "EVIL_GRANT"]
	var restored := AccountProfile.deserialize(tampered)
	# 删封条绕过：entitlements_seal 为空时同样必须 Fail-Closed 清空权限
	var stripped := saved.duplicate(true)
	stripped["entitlements_seal"] = ""
	var restored_stripped := AccountProfile.deserialize(stripped)
	OS.set_environment("KALAR_ENTITLEMENT_KEY", previous_key)
	var passed: bool = restored != null and restored.entitlements.is_empty() \
		and restored_stripped != null and restored_stripped.entitlements.is_empty()
	return {"test": "TC-ACC-08: entitlements 存档密封防篡改与空封条阻断（改档/删封条即回退空）", "passed": passed}

## 执行测试断言：test_character_creation_in_slot
static func test_character_creation_in_slot() -> Dictionary:
	var repository_instance := AccountRepository.get_instance()
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_003"
	account_profile.username = "Artoria"
	repository_instance.save_account(account_profile)

	var call_outcome := AccountSlotBindingSolver.create_character_in_slot(account_profile, "SLOT_01", "阿尔托莉雅", "见习冒险者", false)
	var repository_account: AccountProfile = repository_instance.find_by_id("ACC_003")
	var repository_synced: bool = repository_account != null and repository_account.is_slot_occupied("SLOT_01") \
		and repository_account.get_summary_by_slot("SLOT_01").character_name == "阿尔托莉雅"

	var quick := AccountSlotBindingSolver.quick_create_in_next_slot(account_profile, "莫德雷德")

	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var prov_outcome := AccountSlotBindingSolver.create_character_in_slot(account_profile, "SLOT_03", "高文", "圆桌骑士", false, true)
	var provisioned_slot := account_profile.get_summary_by_slot("SLOT_03")
	var provisioned_key := SaveDataAccessLayer.scoped_slot_name(account_profile.account_id, WorldGatewayModel.GameMode.SINGLE_PLAYER, provisioned_slot.world_id, provisioned_slot.slot_id)
	var load_prov := SaveDataAccessLayer.load_game(provisioned_key)
	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	var prov_passed: bool = bool(prov_outcome.get("success", false)) \
		and bool(prov_outcome.get("provision_result", {}).get("success", false)) \
		and bool(load_prov.get("success", false)) \
		and load_prov.get("data", {}).get("character_info", {}).get("name", "") == "高文" \
		and load_prov.get("data", {}).get("character_info", {}).get("account_id", "") == account_profile.account_id \
		and not provisioned_slot.world_id.is_empty() \
		and not provisioned_slot.save_file_sha256.is_empty()

	var clear := AccountSlotBindingSolver.clear_slot(account_profile, "SLOT_01")
	var clear_synced: bool = repository_account != null and not repository_account.is_slot_occupied("SLOT_01")

	var save_path := "user://saves/%s.json" % provisioned_key
	if FileAccess.file_exists(save_path):
		DirAccess.remove_absolute(save_path)
	var save_bak := save_path + ".bak"
	if FileAccess.file_exists(save_bak):
		DirAccess.remove_absolute(save_bak)
	repository_instance.delete_account("ACC_003")

	var passed: bool = call_outcome.success and quick.success and quick.slot_id == "SLOT_02" \
		and repository_synced and prov_passed and clear.success and clear_synced and not account_profile.is_slot_occupied("SLOT_01")
	return {"test": "TC-ACC-06: 创建角色第一步槽位落盘与快建/清理（含仓储同步与物理预占）", "passed": passed}

## 会话有界化：签发超 session/max_entries 会话后
## 容器尺寸 ≤ 上限；过期条目先于有效条目被清理（过期优先裁剪语义）。
static func test_session_cap_pruning() -> Dictionary:
	AuthService.clear_sessions()
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_CAP"
	account_profile.username = "CapUser"
	account_profile.password_hash_sha256 = AuthService.hash_password("CapPass123")
	var max_entries := maxi(1, GameConfig.get_int("infrastructure.admin", "session/max_entries", 1000))
	# 注入 max_entries + 5 条会话（签发路径自动触发 _prune_sessions）
	var last_token := ""
	for slot_index in range(max_entries + 5):
		var call_outcome := AuthService.authenticate_local("CapUser", "CapPass123", account_profile)
		if call_outcome.get("success", false):
			last_token = str(call_outcome.get("token", ""))
	var capacity_passed: bool = AuthService._sessions.size() <= max_entries
	# 过期优先：将最新会话标记过期，再签发触发 prune → 过期条目被清、容器不涨
	var expired_passed := false
	if capacity_passed and not last_token.is_empty():
		var key := last_token.sha256_text()
		if AuthService._sessions.has(key):
			AuthService._sessions[key]["expires_at"] = 1
			var size_before: int = AuthService._sessions.size()
			var trigger := AuthService.authenticate_local("CapUser", "CapPass123", account_profile)
			expired_passed = trigger.get("success", false) \
				and not AuthService._sessions.has(key) \
				and AuthService._sessions.size() <= max_entries \
				and AuthService._sessions.size() <= size_before
	var passed := capacity_passed and expired_passed
	return {
		"test": "TC-ACC-08: 会话有界化（≤max_entries，过期条目优先清理）",
		"passed": passed,
		"max_entries": max_entries,
		"size": AuthService._sessions.size()
	}


## 单轨盐鉴权契约：标准盐鉴权/错口令拒绝/未加盐旧口令严格拦截/反序列化缺失默认值重设
static func test_salt_single_track_authentication() -> Dictionary:
	var pass_plain := "StandardPass123"
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_SINGLE_SALT"
	account_profile.username = "StandardUser"
	account_profile.salt_version = 1
	account_profile.password_hash_sha256 = AuthService.hash_password(pass_plain)

	# 1. 标准凭证通过鉴权且不存在重铸兼容性字段
	var first_outcome := AuthService.authenticate_local("StandardUser", pass_plain, account_profile)
	var standard_passed: bool = first_outcome.get("success", false) and not first_outcome.has("rehashed") and account_profile.salt_version == 1

	# 2. 错误口令严格拒绝
	var wrong_pass_rejected: bool = not AuthService.authenticate_local("StandardUser", "WrongPass", account_profile).get("success", true)

	# 3. 无盐或低于 salt_version=1 的凭据在单轨加盐体系下严格拦截拒绝
	var raw_hash_account := AccountProfile.new()
	raw_hash_account.account_id = "ACC_RAW_HASH"
	raw_hash_account.username = "RawUser"
	raw_hash_account.salt_version = 0
	raw_hash_account.password_hash_sha256 = pass_plain.sha256_text()
	var raw_rejected: bool = not AuthService.authenticate_local("RawUser", pass_plain, raw_hash_account).get("success", true)

	# 4. 反序列化缺省 salt_version 自动重设默认值 1
	var deserialized := AccountProfile.deserialize({"account_id": "ACC_DESER", "username": "DeserUser"})
	var default_salt_passed: bool = deserialized.salt_version == 1

	var passed: bool = standard_passed and wrong_pass_rejected and raw_rejected and default_salt_passed
	return {
		"test": "TC-ACC-09: 单轨加盐口令鉴权与反序列化默认值重设断言",
		"passed": passed,
		"salt_version": account_profile.salt_version
	}
