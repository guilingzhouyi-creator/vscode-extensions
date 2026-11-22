# ==============================================================================
# 模块归属: 测试框架层 (Tests · 集成测试流水线 (Integration Pipelines))
# 文件路径: res://tests/integration/pipelines/test_account_registration_and_persistence.gd
# 架构定位: Integration Pipeline Test Suite 跨域依赖: 上游: AuthService, AccountRepository | 下游: TestCase,
# AccountProfile
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 覆盖账号标准注册物理落盘、冷启动备份恢复、大小写不敏感查重拦截、复合鉴权自动注册并持久化、历史空盐重铸在持久化仓储中的原子更新以及账号删除与双层索引清理全生命周期断言。
# 退出语义与设计依据: 退出码: 返回全量断言结果 | 设计依据: 业务域第一性原理 / 账号物理仓储与持久化落盘引擎规范
# ==============================================================================

## TestAccountRegistrationAndPersistence：覆盖账号标准注册物理落盘、冷启动备份恢复、大小写不敏感查重拦截、复合鉴权自动注册并持久化、
## 历史空盐重铸在持久化仓储中的原
class_name TestAccountRegistrationAndPersistence
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_tc_arp_01_registration_and_persistence_roundtrip())
	results.append(test_tc_arp_02_memory_reset_and_cold_boot_restore())
	results.append(test_tc_arp_03_duplicate_rejection_and_case_insensitive())
	results.append(test_tc_arp_04_composite_auth_auto_registration())
	results.append(test_tc_arp_05_legacy_salt_rehash_atomic_persistence())
	results.append(test_tc_arp_06_account_deletion_and_index_cleanup())

	_teardown_all_test_artifacts()
	return TestCase.pack_results("账号注册与物理持久化流水线", results)

static func _teardown_all_test_artifacts() -> void:
	var repository_instance := AccountRepository.get_instance()
	var test_usernames: Array[String] = [
		"PersistHero01",
		"ColdBootHero",
		"CaseHero",
		"AutoCompositeHero",
		"LegacyUser05",
		"UserToDelete06"
	]
	for uname in test_usernames:
		var account_profile := repository_instance.find_by_username(uname)
		if account_profile != null:
			repository_instance.delete_account(account_profile.account_id)
	var legacy_account := repository_instance.find_by_id("ACC_LEGACY_05")
	if legacy_account != null:
		repository_instance.delete_account(legacy_account.account_id)
	AccountRepository.reset_for_tests()

## TC-ARP-01: 账号标准注册与物理落盘加载一致性断言
static func _purge_existing_by_username(repository_instance: AccountRepository, uname: String) -> void:
	var existing := repository_instance.find_by_username(uname)
	if existing != null:
		repository_instance.delete_account(existing.account_id)

static func _register_clean_account(repository_instance: AccountRepository, uname: String, plain_pass: String, local_entry: String = "") -> AccountRegistrationDTO.Response:
	_purge_existing_by_username(repository_instance, uname)
	var request_envelope := AccountRegistrationDTO.Request.new()
	request_envelope.username = uname
	request_envelope.password_plain = plain_pass
	if not local_entry.is_empty():
		request_envelope.device_fingerprint = local_entry
	return AuthService.register_account(request_envelope)

## 执行测试断言：test_tc_arp_01_registration_and_persistence_roundtrip
static func test_tc_arp_01_registration_and_persistence_roundtrip() -> Dictionary:
	var repository_instance := AccountRepository.get_instance()
	var uname := "PersistHero01"
	var plain_pass := "ValidPass123"
	var response_envelope := _register_clean_account(repository_instance, uname, plain_pass, "FP_ARP_01")
	if not response_envelope.success or response_envelope.account_id.is_empty():
		return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", false, {"reason": "register_account failed"})

	if not repository_instance.has_account(response_envelope.account_id):
		return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", false, {"reason": "repo missing account_id"})

	if not repository_instance.has_username(uname):
		return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", false, {"reason": "repo missing username"})

	var cached := repository_instance.find_by_id(response_envelope.account_id)
	if cached == null or cached.username != uname:
		return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", false, {"reason": "cached aggregate mismatch"})

	var expected_hash := AuthService.hash_password(plain_pass)
	if cached.password_hash_sha256 != expected_hash:
		return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", false, {"reason": "hash mismatch"})

	var shard_path := repository_instance.get_account_shard_path(response_envelope.account_id)
	if not FileAccess.file_exists(shard_path):
		return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", false, {"reason": "shard file missing on disk"})

	var registry_path := repository_instance.get_registry_file_path()
	if not FileAccess.file_exists(registry_path):
		return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", false, {"reason": "registry file missing on disk"})

	var file_entry := FileAccess.open(shard_path, FileAccess.READ)
	if file_entry == null:
		return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", false, {"reason": "cannot open shard file"})
	var shard_text := file_entry.get_as_text()
	file_entry.close()

	var json := JSON.new()
	if json.parse(shard_text) != OK:
		return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", false, {"reason": "shard json parse failed"})

	var raw_data: Variant = json.get_data()
	var shard_mapping: Dictionary = raw_data if raw_data is Dictionary else {}
	if shard_mapping.get("account_id", "") != response_envelope.account_id or shard_mapping.get("username", "") != uname:
		return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", false, {"reason": "shard json data mismatch"})

	return TestCase.make_result("TC-ARP-01: 账号标准注册与物理落盘加载一致性断言", true)

## TC-ARP-02: 内存仓储重置与冷启动后磁盘备份加载恢复（模拟重启恢复）
static func test_tc_arp_02_memory_reset_and_cold_boot_restore() -> Dictionary:
	var repository_instance := AccountRepository.get_instance()
	var uname := "ColdBootHero"
	var plain_pass := "ColdPass456"
	var registry_response := _register_clean_account(repository_instance, uname, plain_pass)
	if not registry_response.success:
		return TestCase.make_result("TC-ARP-02: 内存仓储重置与冷启动后磁盘加载自愈（模拟重启恢复）", false, {"reason": "registration failed"})

	var original_id := registry_response.account_id
	var original_hash := AuthService.hash_password(plain_pass)

	# 模拟冷启动重置：清空内存缓存与单例
	AccountRepository.reset_for_tests()
	var cold_repository := AccountRepository.get_instance()
	if cold_repository.is_loaded():
		return TestCase.make_result("TC-ARP-02: 内存仓储重置与冷启动后磁盘加载自愈（模拟重启恢复）", false, {"reason": "reset failed"})

	var load_outcome: Dictionary = cold_repository.load_all()
	if not bool(load_outcome.get("success", false)):
		return TestCase.make_result("TC-ARP-02: 内存仓储重置与冷启动后磁盘加载自愈（模拟重启恢复）", false, {"reason": "load_all failed"})

	if not cold_repository.has_account(original_id):
		return TestCase.make_result("TC-ARP-02: 内存仓储重置与冷启动后磁盘加载自愈（模拟重启恢复）", false, {"reason": "account not restored"})

	var restored := cold_repository.find_by_id(original_id)
	if restored == null or restored.username != uname:
		return TestCase.make_result("TC-ARP-02: 内存仓储重置与冷启动后磁盘加载自愈（模拟重启恢复）", false, {"reason": "restored username mismatch"})

	if restored.password_hash_sha256 != original_hash or restored.salt_version != 1:
		return TestCase.make_result("TC-ARP-02: 内存仓储重置与冷启动后磁盘加载自愈（模拟重启恢复）", false, {"reason": "restored credentials mismatch"})

	return TestCase.make_result("TC-ARP-02: 内存仓储重置与冷启动后磁盘加载自愈（模拟重启恢复）", true)

## TC-ARP-03: 重名冲突拦截与不区分大小写检索
static func test_tc_arp_03_duplicate_rejection_and_case_insensitive() -> Dictionary:
	var repository_instance := AccountRepository.get_instance()
	var uname := "CaseHero"
	var registry_response := _register_clean_account(repository_instance, uname, "Pass12345")
	if not registry_response.success:
		return TestCase.make_result("TC-ARP-03: 重名冲突拦截与不区分大小写检索", false, {"reason": "initial registration failed"})

	# 小写重名注册拦截
	var request_lower := AccountRegistrationDTO.Request.new()
	request_lower.username = "casehero"
	request_lower.password_plain = "OtherPass1"
	var response_lower := AuthService.register_account(request_lower)
	if response_lower.success or response_lower.error_code != "ERR_ACCOUNT_ALREADY_EXISTS":
		return TestCase.make_result("TC-ARP-03: 重名冲突拦截与不区分大小写检索", false, {"reason": "lowercase duplicate not rejected"})

	# 大写重名注册拦截
	var request_upper := AccountRegistrationDTO.Request.new()
	request_upper.username = "CASEHERO"
	request_upper.password_plain = "OtherPass2"
	var response_upper := AuthService.register_account(request_upper)
	if response_upper.success or response_upper.error_code != "ERR_ACCOUNT_ALREADY_EXISTS":
		return TestCase.make_result("TC-ARP-03: 重名冲突拦截与不区分大小写检索", false, {"reason": "uppercase duplicate not rejected"})

	# 仓储大小写不敏感检索
	if not repository_instance.has_username("casehero") or not repository_instance.has_username("CASEHERO"):
		return TestCase.make_result("TC-ARP-03: 重名冲突拦截与不区分大小写检索", false, {"reason": "has_username case sensitivity error"})

	var found_lower := repository_instance.find_by_username("casehero")
	var found_upper := repository_instance.find_by_username("CASEHERO")
	if found_lower == null or found_upper == null or found_lower.account_id != registry_response.account_id:
		return TestCase.make_result("TC-ARP-03: 重名冲突拦截与不区分大小写检索", false, {"reason": "find_by_username case mismatch"})

	return TestCase.make_result("TC-ARP-03: 重名冲突拦截与不区分大小写检索", true)

## TC-ARP-04: 复合鉴权自动注册并持久化
static func test_tc_arp_04_composite_auth_auto_registration() -> Dictionary:
	var repository_instance := AccountRepository.get_instance()
	var uname := "AutoCompositeHero"
	var plain_pass := "AutoPass789"
	_purge_existing_by_username(repository_instance, uname)

	var comp_request := AccountCompositeAuthDTO.Request.new()
	comp_request.username = uname
	comp_request.password_plain = plain_pass
	comp_request.action_mode = AccountCompositeAuthDTO.MODE_AUTO

	var comp_response := AuthService.composite_authenticate(comp_request)
	if not comp_response.success or not comp_response.is_new_registration:
		return TestCase.make_result("TC-ARP-04: 复合鉴权自动注册并持久化", false, {"reason": "composite registration failed"})

	if comp_response.session_token.is_empty():
		return TestCase.make_result("TC-ARP-04: 复合鉴权自动注册并持久化", false, {"reason": "session token is empty"})

	if not repository_instance.has_account(comp_response.account_id) or not repository_instance.has_username(uname):
		return TestCase.make_result("TC-ARP-04: 复合鉴权自动注册并持久化", false, {"reason": "repository missing auto registered account"})

	var shard_path := repository_instance.get_account_shard_path(comp_response.account_id)
	if not FileAccess.file_exists(shard_path):
		return TestCase.make_result("TC-ARP-04: 复合鉴权自动注册并持久化", false, {"reason": "auto registered shard missing"})

	# 纯登录二次验证
	var login_request := AccountCompositeAuthDTO.Request.new()
	login_request.username = uname
	login_request.password_plain = plain_pass
	login_request.action_mode = AccountCompositeAuthDTO.MODE_LOGIN_ONLY
	var login_response := AuthService.composite_authenticate(login_request)
	if not login_response.success or login_response.is_new_registration or login_response.account_id != comp_response.account_id:
		return TestCase.make_result("TC-ARP-04: 复合鉴权自动注册并持久化", false, {"reason": "subsequent login failed"})

	return TestCase.make_result("TC-ARP-04: 复合鉴权自动注册并持久化", true)

## TC-ARP-05: 历史空盐重铸在持久化仓储中的原子更新
static func test_tc_arp_05_legacy_salt_rehash_atomic_persistence() -> Dictionary:
	var repository_instance := AccountRepository.get_instance()
	var legacy_id := "ACC_LEGACY_05"
	var legacy_uname := "LegacyUser05"
	var legacy_pass := "LegacyPass05"

	var existing := repository_instance.find_by_id(legacy_id)
	if existing != null:
		repository_instance.delete_account(legacy_id)

	var legacy_account := AccountProfile.new()
	legacy_account.account_id = legacy_id
	legacy_account.username = legacy_uname
	legacy_account.password_hash_sha256 = legacy_pass.sha256_text()
	legacy_account.salt_version = 0
	legacy_account.is_guest_mode = false

	var save_outcome: Dictionary = repository_instance.save_account(legacy_account)
	if not bool(save_outcome.get("success", false)):
		return TestCase.make_result("TC-ARP-05: 单轨加盐体系对未加盐旧凭据Fail-Closed拦截", false, {"reason": "account save failed"})

	var auth_outcome: Dictionary = AuthService.authenticate_local(legacy_uname, legacy_pass, legacy_account)
	if bool(auth_outcome.get("success", true)):
		return TestCase.make_result("TC-ARP-05: 单轨加盐体系对未加盐旧凭据Fail-Closed拦截", false, {"reason": "unsalted account must be rejected"})

	if legacy_account.salt_version != 0:
		return TestCase.make_result("TC-ARP-05: 单轨加盐体系对未加盐旧凭据Fail-Closed拦截", false, {"reason": "rejected account must not mutate salt_version"})

	# 冷启动验证磁盘数据未被隐式迁移或篡改
	AccountRepository.reset_for_tests()
	var fresh_repository := AccountRepository.get_instance()
	fresh_repository.load_all()

	var disk_account := fresh_repository.find_by_id(legacy_id)
	if disk_account == null:
		return TestCase.make_result("TC-ARP-05: 单轨加盐体系对未加盐旧凭据Fail-Closed拦截", false, {"reason": "account missing after cold boot"})

	if disk_account.salt_version != 0 or disk_account.password_hash_sha256 != legacy_pass.sha256_text():
		return TestCase.make_result("TC-ARP-05: 单轨加盐体系对未加盐旧凭据Fail-Closed拦截", false, {"reason": "disk credential unexpectedly mutated"})

	return TestCase.make_result("TC-ARP-05: 单轨加盐体系对未加盐旧凭据Fail-Closed拦截", true)

## TC-ARP-06: 账号删除与索引清理
static func test_tc_arp_06_account_deletion_and_index_cleanup() -> Dictionary:
	var repository_instance := AccountRepository.get_instance()
	var uname := "UserToDelete06"
	var registry_response := _register_clean_account(repository_instance, uname, "DelPass123")
	if not registry_response.success:
		return TestCase.make_result("TC-ARP-06: 账号删除与索引清理", false, {"reason": "registration failed"})

	var account_identifier := registry_response.account_id
	var shard_path := repository_instance.get_account_shard_path(account_identifier)
	if not FileAccess.file_exists(shard_path):
		return TestCase.make_result("TC-ARP-06: 账号删除与索引清理", false, {"reason": "shard missing before delete"})

	var delete_passed := repository_instance.delete_account(account_identifier)
	if not delete_passed:
		return TestCase.make_result("TC-ARP-06: 账号删除与索引清理", false, {"reason": "delete_account returned false"})

	if repository_instance.has_account(account_identifier) or repository_instance.has_username(uname):
		return TestCase.make_result("TC-ARP-06: 账号删除与索引清理", false, {"reason": "account still exists in cache"})

	if repository_instance.find_by_id(account_identifier) != null or repository_instance.find_by_username(uname) != null:
		return TestCase.make_result("TC-ARP-06: 账号删除与索引清理", false, {"reason": "account still findable in cache"})

	if FileAccess.file_exists(shard_path):
		return TestCase.make_result("TC-ARP-06: 账号删除与索引清理", false, {"reason": "shard still exists on disk"})

	# 冷启动验证已彻底清除
	AccountRepository.reset_for_tests()
	var clean_repository := AccountRepository.get_instance()
	clean_repository.load_all()

	if clean_repository.has_account(account_identifier) or clean_repository.has_username(uname):
		return TestCase.make_result("TC-ARP-06: 账号删除与索引清理", false, {"reason": "deleted account reappeared after reload"})

	return TestCase.make_result("TC-ARP-06: 账号删除与索引清理", true)
