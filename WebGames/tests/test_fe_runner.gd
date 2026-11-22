# ==============================================================================
# 模块归属: 自动化测试层 (Tests · 前端专项测试运行器)
# 文件路径: res://tests/test_fe_runner.gd
# 架构定位: Headless Frontend Test Suite Runner
# 依赖与触发: 触发方: CLI 专项验证 | 上游: 前端护栏与视图单测集 | 下游: 控制台测试汇总
# 职责说明: 在无头 Godot 中独立执行前端架构边界护栏与全部视图表现层白模单元测试。
# 退出语义与设计依据: SceneTree 入口，0=全通过, 1=存在失败 | 设计依据: 前后端严格边界隔离测试规范
# ==============================================================================

## TestFeRunner：前端专项测试独立无头运行器
class_name TestFeRunner
extends SceneTree

const SuiteFeBoundaryGuard = preload("res://tests/guards/test_frontend_boundary_guard.gd")
const SuiteFeBoundary = preload("res://tests/unit/frontend/test_frontend_boundary.gd")
const SuiteFeArch = preload("res://tests/unit/frontend/test_frontend_architecture_and_bootstrap.gd")
const SuiteFeUiState = preload("res://tests/unit/frontend/test_frontend_ui_state_and_mock.gd")
const SuiteFeInfra = preload("res://tests/unit/frontend/test_frontend_infrastructure.gd")
const SuiteFeRobust = preload("res://tests/unit/frontend/test_frontend_robustness.gd")
const SuiteFeErrorDomain = preload("res://tests/unit/frontend/test_frontend_error_domain.gd")
const SuiteFe01 = preload("res://tests/unit/frontend/test_fe_01_account_entry.gd")
const SuiteFe02 = preload("res://tests/unit/frontend/test_fe_02_main_hud.gd")
const SuiteFe03 = preload("res://tests/unit/frontend/test_fe_03_character_progression.gd")
const SuiteFe04 = preload("res://tests/unit/frontend/test_fe_04_combat_view.gd")
const SuiteFe05 = preload("res://tests/unit/frontend/test_fe_05_economy_trade.gd")
const SuiteFe06 = preload("res://tests/unit/frontend/test_fe_06_gacha_wish.gd")
const SuiteFe07 = preload("res://tests/unit/frontend/test_fe_07_quest_causality.gd")
const SuiteFe08 = preload("res://tests/unit/frontend/test_fe_08_mail_system.gd")
const SuiteFe09 = preload("res://tests/unit/frontend/test_fe_09_guild_social.gd")
const SuiteFe10 = preload("res://tests/unit/frontend/test_fe_10_world_map.gd")
const SuiteFe11 = preload("res://tests/unit/frontend/test_fe_11_monster_ecology.gd")
const SuiteFe12 = preload("res://tests/unit/frontend/test_fe_12_crafting_workshop.gd")
const SuiteFe13 = preload("res://tests/unit/frontend/test_fe_13_grimoire_authoring.gd")
const SuiteFe14 = preload("res://tests/unit/frontend/test_fe_14_notification_bulletin.gd")
const SuiteFe15 = preload("res://tests/unit/frontend/test_fe_15_settings_center.gd")
const SuiteFe16 = preload("res://tests/unit/frontend/test_fe_16_system_save.gd")
const SuiteFe17 = preload("res://tests/unit/frontend/test_fe_17_misc_edge.gd")
const SuiteFeModStudio = preload("res://tests/unit/frontend/test_fe_mod_workbench_studio.gd")

const TEST_SUITES := [
	SuiteFeBoundaryGuard, SuiteFeBoundary, SuiteFeArch, SuiteFeUiState, SuiteFeInfra,
	SuiteFeRobust, SuiteFeErrorDomain, SuiteFe01, SuiteFe02, SuiteFe03, SuiteFe04,
	SuiteFe05, SuiteFe06, SuiteFe07, SuiteFe08, SuiteFe09, SuiteFe10, SuiteFe11,
	SuiteFe12, SuiteFe13, SuiteFe14, SuiteFe15, SuiteFe16, SuiteFe17, SuiteFeModStudio,
]

var _has_executed: bool = false

func _initialize() -> void:
	pass

func _process(_delta: float) -> bool:
	if _has_executed:
		return true
	_has_executed = true
	_execute_fe_suites()
	return false

func _execute_fe_suites() -> void:
	print("\n==============================================================================")
	print("  🎨  卡拉尔世界引擎 (KALAR WORLD ENGINE) - 前端全域专项测试执行  🎨")
	print("==============================================================================\n")

	var test_classes := TEST_SUITES

	var initial_orphan_count := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var all_passed := true
	var total_tests := 0
	var passed_tests := 0

	for suite_class in test_classes:
		var suite_stats := _run_single_fe_suite(suite_class)
		total_tests += int(suite_stats.get("total", 0))
		passed_tests += int(suite_stats.get("passed", 0))
		if not bool(suite_stats.get("all_passed", false)):
			all_passed = false

	_reset_all_fe_singletons()
	var orphan_delta := maxi(0, int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT)) - initial_orphan_count)
	if orphan_delta > 0:
		all_passed = false
		print("[ FAIL ] ObjectDB / Orphan Node 泄漏检测: delta=%d" % orphan_delta)

	print("\n==============================================================================")
	if all_passed:
		print("  总计: %d/%d 测试用例通过 | 孤立节点增量: %d | 结果: ALL PASS" % [passed_tests, total_tests, orphan_delta])
	else:
		print("  总计: %d/%d 通过 | 孤立节点增量: %d | 结果: FAIL" % [passed_tests, total_tests, orphan_delta])
	print("==============================================================================\n")
	quit(0 if all_passed else 1)

## 执行单个前端测试套件并返回标准化统计字典（保持主循环控制流扁平）
func _run_single_fe_suite(test_script: Variant) -> Dictionary:
	if test_script == null:
		print("[ FAIL ] 套件加载失败 (null)")
		return {"all_passed": false, "passed": 0, "total": 0}
	var suite_result: Dictionary = test_script.run_all_tests()
	var suite_name: String = str(suite_result.get("domain", "未知套件"))
	var suite_all_passed: bool = bool(suite_result.get("all_passed", false))
	var passed_count: int = int(suite_result.get("passed_count", suite_result.get("passed", 0)))
	var total_count: int = int(suite_result.get("total_count", suite_result.get("total", 0)))
	if suite_all_passed:
		print("[ PASS ] %s (%d/%d PASS)" % [suite_name, passed_count, total_count])
		return {"all_passed": true, "passed": passed_count, "total": total_count}
	print("[ FAIL ] %s (%d/%d PASS)" % [suite_name, passed_count, total_count])
	for item_variant in suite_result.get("results", []):
		if item_variant is Dictionary and not bool((item_variant as Dictionary).get("passed", false)):
			var failed_entry := item_variant as Dictionary
			var detail_text := str(failed_entry.get("detail", failed_entry.get("error", ""))).strip_edges()
			var case_title := str(failed_entry.get("test", failed_entry.get("name", "未命名测试")))
			print("    ❌  %s%s" % [case_title, "" if detail_text.is_empty() else (" (%s)" % detail_text)])
	return {"all_passed": false, "passed": passed_count, "total": total_count}

## 对称释放全部前端基础设施与领域服务单例，防止 headless 退出时触发 ObjectDB/Node 析构悬空
func _reset_all_fe_singletons() -> void:
	DialogManager.reset_instance()
	DrawerManager.reset_instance()
	ContextMenuManager.reset_instance()
	TooltipManager.reset_instance()
	ModalManager.reset_instance()
	FocusInputManager.reset_instance()
	RedDotTreeManager.reset_instance()
	UIAudioBridge.reset_instance()
	CutsceneEventBridge.reset_for_tests()
	ThemeManager.reset_instance()
	AppLifecycleFSM.reset_instance()
	ServiceLocator.clear_active_gateway()
	ServiceLocator.reset()
	RealServiceContainer.reset_instance()
	MockServiceContainer.reset_instance()
	NavManager.reset_instance()
	UIIntermediary.teardown_for_tests()
	UITextResolver.reset_instance()
	UIBindingRegistry.reset_instance()
