# ==============================================================================
# 模块归属: 架构护栏与表现层纯度测试 (Tests · Guards · Presentation Purity)
# 文件路径: res://tests/guards/test_frontend_presentation_purity.gd
# 架构定位: Static Guard Test Suite for Pure Presentation & Server-Side Authority
# 依赖与触发: 上游: TestRegistry | 下游: frontend/components/**, frontend/views/**, contracts, i18n JSON
# 职责说明: 守卫表现层新增页面/组件/模态框不越权承载后端存储、随机数、概率、密码学或敏感持久化逻辑，并验证双语与协议零延迟关闭。
# 退出语义与设计依据: 纯呈现解耦与后端权威计算不变量
# ==============================================================================

## TestFrontendPresentationPurity：前端纯呈现边界与双语/协议闭合静态护栏测试套件
class_name TestFrontendPresentationPurity
extends RefCounted

const COMPONENT_DIR: String = "res://frontend/components"
const MODAL_DIR: String = "res://frontend/presentation/modals"
const CATALOG_FILE: String = "res://backend/contracts/endpoints/backend_protocol_catalog.gd"
const I18N_ZH_FILE: String = "res://config/i18n/zh_CN.json"
const I18N_EN_FILE: String = "res://config/i18n/en_US.json"

## 执行全部表现层纯度与闭合守卫测试并返回汇总结果
static func run_all_tests() -> Dictionary:
	var case_results: Array[Dictionary] = []
	case_results.append(_test_modals_extend_base_modal())
	case_results.append(_test_zero_authority_leaks_in_presentation())
	case_results.append(_test_i18n_bilingual_parity_and_keys())
	case_results.append(_test_protocol_catalog_zero_deferred())

	var all_passed := true
	var passed_count := 0
	for case_entry in case_results:
		if bool(case_entry.get("passed", false)):
			passed_count += 1
		else:
			all_passed = false
	return {
		"domain": "frontend_presentation_purity_guard",
		"total": case_results.size(),
		"passed": passed_count,
		"all_passed": all_passed,
		"results": case_results
	}

static func _collect_gd_files(directory_path: String, collected: Array[String]) -> void:
	var directory := DirAccess.open(directory_path)
	if directory == null:
		return
	directory.list_dir_begin()
	var entry_name := directory.get_next()
	while not entry_name.is_empty():
		if not entry_name.begins_with("."):
			var full_path := directory_path.path_join(entry_name)
			if directory.current_is_dir():
				_collect_gd_files(full_path, collected)
			elif entry_name.ends_with(".gd"):
				collected.append(full_path)
		entry_name = directory.get_next()
	directory.list_dir_end()

static func _test_modals_extend_base_modal() -> Dictionary:
	var modal_files: Array[String] = []
	_collect_gd_files(MODAL_DIR, modal_files)
	var offenders: Array[String] = []
	for modal_path in modal_files:
		var source_text := FileAccess.get_file_as_string(modal_path)
		if not source_text.contains("extends BaseModal"):
			offenders.append(modal_path)
	var validation_passed := TestCase.assert_eq(offenders.size(), 0, "presentation/modals 下模态框必须继承 BaseModal: %s" % str(offenders))
	return TestCase.make_result("modals_extend_base_modal", validation_passed, {"offenders": offenders})

static func _test_zero_authority_leaks_in_presentation() -> Dictionary:
	var inspected_files: Array[String] = []
	_collect_gd_files(COMPONENT_DIR, inspected_files)
	_collect_gd_files(MODAL_DIR, inspected_files)
	var forbidden_tokens: Array[String] = [
		"AccountRepository",
		"WorldArchiveRepository",
		"CryptoIntegrityLib",
		"GachaProbabilitySolver",
		"FileAccess.open",
		"randi(",
		"randf("
	]
	var offenders: Array[String] = []
	for file_path in inspected_files:
		var clean_source := TestArchitectureGuardDomain._strip_comments(FileAccess.get_file_as_string(file_path))
		for token in forbidden_tokens:
			if clean_source.contains(token):
				offenders.append("%s:%s" % [file_path, token])
	var validation_passed := TestCase.assert_eq(offenders.size(), 0, "表现层组件与模态框严禁触碰敏感后端仓/随机/文件IO: %s" % str(offenders))
	return TestCase.make_result("zero_backend_authority_leaks_in_presentation", validation_passed, {"offenders": offenders})

static func _test_i18n_bilingual_parity_and_keys() -> Dictionary:
	var zh_map := JSON.parse_string(FileAccess.get_file_as_string(I18N_ZH_FILE)) as Dictionary
	var en_map := JSON.parse_string(FileAccess.get_file_as_string(I18N_EN_FILE)) as Dictionary
	var is_parity_valid: bool = (zh_map != null) and (en_map != null) and (zh_map.size() == en_map.size())
	var missing_english: Array[String] = []
	if zh_map != null and en_map != null:
		for key_name in zh_map.keys():
			if not en_map.has(key_name):
				missing_english.append(str(key_name))
	var validation_passed: bool = is_parity_valid and missing_english.is_empty() and zh_map.has("ui.account_home.title") and zh_map.has("ui.esc.action.logout_account")
	return TestCase.make_result("i18n_bilingual_parity_and_component_keys", validation_passed, {"missing_en": missing_english})

static func _test_protocol_catalog_zero_deferred() -> Dictionary:
	var catalog_source := TestArchitectureGuardDomain._strip_comments(FileAccess.get_file_as_string(CATALOG_FILE))
	var active_deferred := catalog_source.contains(", UI_DEF,")
	var validation_passed := TestCase.assert_false(active_deferred, "BackendProtocolCatalog 不得遗留已安排落地的 UI_DEF 延迟端点")
	return TestCase.make_result("protocol_catalog_zero_deferred", validation_passed)
