# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_full_chain_backend_helper.gd
# 架构定位: Integration Test Harness Helper
# 依赖与触发: 由 TestFullChainBackendProtocolAndLifecyclePipeline 消费
# 职责说明: 提供全流程无头集成测试环境装配、沙箱目录擦除与统一请求派发辅助方法。
# 退出语义与设计依据: 全流程无头验收规约与物理资源安全回收
# ==============================================================================

## TestFullChainBackendHelper：全流程无头集成测试装配辅助类
class_name TestFullChainBackendHelper
extends RefCounted

const TEST_ACCOUNTS_PATH: String = "user://test_chain_accounts/account_registry.json"
const TEST_WORLDS_ROOT: String = "user://test_chain_worlds/"

## 初始化集成测试沙盒目录与运行时服务容器
static func setup_env() -> void:
	teardown_env()
	GameConfig.ensure_loaded()
	GameBootstrap.assemble()
	AccountRepository.get_instance().set_custom_registry_path(TEST_ACCOUNTS_PATH)
	WorldArchiveRepository.get_instance().set_custom_root_dir(TEST_WORLDS_ROOT)

## 清理集成测试沙盒残留并释放运行时状态
static func teardown_env() -> void:
	WorldSessionRuntimeService.reset_for_tests()
	HumanControlLeaseManager.reset_for_tests()
	UnifiedProtocolFactory.reset_for_tests()
	UnifiedProtocolDispatcher.reset_custom_handlers_for_tests()
	SaveDataAccessLayer.reset_for_tests()
	RuntimeModeGate.reset_for_tests()
	PrologueCutscenePort.reset_for_tests()
	AuthService.clear_sessions()
	AccountRepository.reset_for_tests()
	WorldArchiveRepository.reset_for_tests()
	GameLifecycleManager.reset_for_test()
	GameBootstrap.teardown()
	remove_test_dir_recursive("user://test_chain_accounts")
	remove_test_dir_recursive("user://test_chain_worlds")
	for test_slot_id in ["slot_99", "slot_guard_05", "slot_empty_strict", "slot_empty_force"]:
		for extension in [".kalar_save", ".bak", ".tmp", ".sav"]:
			var vault_file_path := "user://offline_vault/%s%s" % [test_slot_id, extension]
			if FileAccess.file_exists(vault_file_path):
				DirAccess.remove_absolute(vault_file_path)

## 递归删除测试临时目录
static func remove_test_dir_recursive(directory_path: String) -> void:
	if not DirAccess.dir_exists_absolute(directory_path):
		return
	var directory_access := DirAccess.open(directory_path)
	if directory_access == null:
		return
	directory_access.list_dir_begin()
	var file_name := directory_access.get_next()
	while not file_name.is_empty():
		if file_name != "." and file_name != "..":
			var sub := directory_path.path_join(file_name)
			if directory_access.current_is_dir():
				remove_test_dir_recursive(sub)
			else:
				DirAccess.remove_absolute(sub)
		file_name = directory_access.get_next()
	directory_access.list_dir_end()
	DirAccess.remove_absolute(directory_path)

## 向测试运行时分发结构化请求指令
static func dispatch(
	domain: String,
	action_type: String,
	payload: Dictionary = {},
	token: String = "",
	account_id: String = "",
	character_id: String = ""
) -> UnifiedResponseEnvelopeDTO:
	var request_envelope := UnifiedProtocolFactory.create_human_request(domain, action_type, payload, token, account_id, character_id)
	return UnifiedProtocolDispatcher.dispatch_request(request_envelope)
