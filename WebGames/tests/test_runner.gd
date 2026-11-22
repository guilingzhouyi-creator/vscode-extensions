# ==============================================================================
# 模块归属: 自动化测试层 (Tests · 全域单测主调度器)
# 文件路径: res://tests/test_runner.gd
# 架构定位: Headless Unified Test Suite Runner
# 依赖与触发: 触发方: test-run CLI | 上游: TestRegistry | 下游: tests/reports/test_latest.json
# 职责说明: 汇聚全域注册测试套件并顺序执行，校验证明全通过、零 ObjectDB/RID 泄漏后输出汇总报告。
# 退出语义与设计依据: SceneTree 入口，0=全通过, 1=存在失败或资源泄漏 | 设计依据: 统一单测注册表契约
# ==============================================================================

## TestRunner：全量无头自动化测试运行主调度器
class_name TestRunner
extends SceneTree

const TestRegistryClass = preload("res://tests/test_registry.gd")

var _has_executed: bool = false

## 检查测试套件是否具备合法的 run_all_tests 入口
func _is_valid_suite(test_cls: Variant) -> bool:
	if test_cls == null:
		return false
	if test_cls.has_method("run_all_tests"):
		return true
	if test_cls is Object:
		for method_entry in test_cls.get_script_method_list():
			if method_entry.get("name") == "run_all_tests":
				return true
	return false

## 报告无效测试套件并记录失败信息
func _report_invalid_suite(test_cls: Variant, failure_reports: Array[Dictionary]) -> void:
	if test_cls == null:
		print("[ FAIL ] === 未知测试套件 === (0/1 PASS)")
		print("    ❌  测试套件脚本加载失败 (null)\n")
		failure_reports.append({ "domain": "未知测试套件", "test": "测试套件脚本加载失败 (null)" })
		return

	var domain_name: String = test_cls.resource_path if (test_cls is Resource and not test_cls.resource_path.is_empty()) else "未实现套件"
	print("[ FAIL ] === %s === (0/1 PASS)" % domain_name)
	print("    ❌  测试套件未暴露 run_all_tests() 入口")
	if test_cls is GDScript:
		var can_instantiate_script: bool = test_cls.can_instantiate()
		var reload_code: int = test_cls.reload()
		print("        [DEBUG] can_instantiate=%s, reload=%d" % [can_instantiate_script, reload_code])
	print("")
	failure_reports.append({ "domain": domain_name, "test": "未暴露 run_all_tests() 入口" })

## 打印单个套件内各测试项结果
func _print_suite_item_results(domain_name: String, suite_all_passed: bool, result_entries: Array, failure_reports: Array[Dictionary]) -> void:
	if suite_all_passed:
		for item: Variant in result_entries:
			if item is Dictionary:
				var entry_map: Dictionary = item as Dictionary
				print("    ✅  %s" % entry_map.get("test", entry_map.get("name", entry_map.get("title", "未命名测试项"))))
		return

	for item: Variant in result_entries:
		if not (item is Dictionary):
			continue
		var entry_map: Dictionary = item as Dictionary
		var case_passed: bool = entry_map.get("passed", false)
		var case_name: String = entry_map.get("test", entry_map.get("name", entry_map.get("title", "未命名测试项")))
		if case_passed:
			print("    ✅  %s" % case_name)
		else:
			var detail_raw: Variant = entry_map.get("details", entry_map.get("detail", entry_map.get("message", entry_map.get("error", ""))))
			var detail_text: String = str(detail_raw) if detail_raw != null and str(detail_raw) != "{}" else ""
			if detail_text != "":
				print("    ❌  %s [FAILED]: %s" % [case_name, detail_text])
			else:
				print("    ❌  %s [FAILED]" % case_name)
			failure_reports.append({ "domain": domain_name, "test": case_name })

	if result_entries.is_empty():
		print("    ❌  测试套件未返回任何结果项")
		failure_reports.append({ "domain": domain_name, "test": "未返回任何结果项" })

## 执行单套件并打印日志，返回单套件统计
func _run_suite_and_report(test_cls: Variant, failure_reports: Array[Dictionary]) -> Dictionary:
	var suite_report: Dictionary = test_cls.call("run_all_tests") if not test_cls.has_method("run_all_tests") else test_cls.run_all_tests()
	var domain_name: String = suite_report.get("domain", "未知测试套件")
	var suite_all_passed: bool = suite_report.get("all_passed", false)
	var result_entries: Array = suite_report.get("results", [])
	var total_cases: int = suite_report.get("total_count", result_entries.size())
	var passed_cases: int = suite_report.get("passed_count", 0)

	if passed_cases == 0 and not result_entries.is_empty():
		for entry_variant: Variant in result_entries:
			if entry_variant is Dictionary and (entry_variant as Dictionary).get("passed", false):
				passed_cases += 1

	var status_tag: String = "[ PASS ]" if suite_all_passed else "[ FAIL ]"
	print("%s === %s === (%d/%d PASS)" % [status_tag, domain_name, passed_cases, total_cases])
	_print_suite_item_results(domain_name, suite_all_passed, result_entries, failure_reports)
	print("")

	return { "is_ok": suite_all_passed, "passed": passed_cases, "total": total_cases }

## 输出最终验收报告
func _print_final_summary(
	passed_domains: int,
	total_domains: int,
	passed_assertions: int,
	total_assertions: int,
	failure_reports: Array[Dictionary],
	initial_orphan_count: int = 0
) -> void:
	print("==============================================================================")
	print("  📊 测试验收汇总报告 (DoD Verification Summary)")
	print("==============================================================================")
	var domain_rate: float = (float(passed_domains) / float(total_domains)) * 100.0
	var assertion_rate: float = (float(passed_assertions) / float(total_assertions)) * 100.0 if total_assertions > 0 else 0.0

	print("  套件通过率: %d / %d 套件 (%.1f%%)" % [passed_domains, total_domains, domain_rate])
	print("  断言通过率: %d / %d 测试项 (%.1f%%)" % [passed_assertions, total_assertions, assertion_rate])
	print("")

	NavManager.reset_instance()
	UIBindingRegistry.reset_instance()
	_reset_all_runtime_singletons()
	var orphan_delta: int = maxi(0, int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT)) - initial_orphan_count)
	if orphan_delta > 0:
		failure_reports.append({
			"domain": "Runtime Leak Guard",
			"test": "ObjectDB / Orphan Node 泄漏检测 (delta=%d)" % orphan_delta
		})

	if failure_reports.is_empty() and passed_domains == total_domains:
		print("  🎉 恭喜！卡拉尔世界引擎全域 %d 套测试套件全量单元测试 100%% 验收通过！（孤立节点增量: %d）" % [total_domains, orphan_delta])
		print("==============================================================================\n")
		quit(0)
	else:
		print("  ⚠️  存在未通过测试项（共 %d 项未通过，失败套件数: %d，孤立节点增量: %d）：" % [failure_reports.size(), total_domains - passed_domains, orphan_delta])
		for rep: Dictionary in failure_reports:
			print("    ❌ [%s] %s" % [rep.get("domain", ""), rep.get("test", "")])
		print("==============================================================================\n")
		quit(1)

## 对称释放全部前端与基础设施单例，避免 headless 退出期产生 ObjectDB / Node / RID 泄漏
func _reset_all_runtime_singletons() -> void:
	DialogManager.reset_instance()
	DrawerManager.reset_instance()
	ContextMenuManager.reset_instance()
	TooltipManager.reset_instance()
	ModalManager.reset_instance()
	FocusInputManager.reset_instance()
	RedDotTreeManager.reset_instance()
	UIAudioBridge.reset_instance()
	ThemeManager.reset_instance()
	AppLifecycleFSM.reset_instance()
	ServiceLocator.clear_active_gateway()
	ServiceLocator.reset()
	RealServiceContainer.reset_instance()
	MockServiceContainer.reset_instance()
	UIIntermediary.teardown_for_tests()
	UITextResolver.reset_instance()
	HudEventBridge.reset_for_tests()
	CutsceneEventBridge.reset_for_tests()
	GameBootstrap.teardown()

## 注意：必须重写 _initialize() 而非 _init()。
## _init() 是构造期，此时 SceneTree 尚未就绪，在其中调用 quit() 会导致进程
## 以 SIGSEGV (退出码 139) 终止——测试全部通过但 CI 判定失败，且极难察觉。
func _initialize() -> void:
	pass

func _process(_delta: float) -> bool:
	if _has_executed:
		return true
	_has_executed = true
	_run_all_suites()
	return false

func _run_all_suites() -> void:
	# 全域启动装配（幂等）：GameConfig 就绪 + 物品注册表 + 内置 GM 命令，
	# 测试运行器作为 CLI 运行时入口覆盖真实装配路径
	GameBootstrap.assemble()
	var initial_orphan_count: int = int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var test_classes: Array = TestRegistryClass.get_all_engine_test_classes()
	if test_classes == null or test_classes.is_empty():
		printerr("❌ 致命错误：TestRegistry 未返回任何有效测试套件")
		quit(1)
		return

	# 领域总数取自注册表，避免新增领域后标题数字与实际执行数失同步
	print("\n==============================================================================")
	print("  ⚔️  卡拉尔世界引擎 (KALAR WORLD ENGINE) - 全域 %d 套测试套件自动化执行  ⚔️" % test_classes.size())
	print("==============================================================================\n")

	var total_domains: int = test_classes.size()
	var passed_domains: int = 0
	var total_assertions: int = 0
	var passed_assertions: int = 0
	var failure_reports: Array[Dictionary] = []

	for test_cls: Variant in test_classes:
		if not _is_valid_suite(test_cls):
			total_assertions += 1
			_report_invalid_suite(test_cls, failure_reports)
			continue

		var suite_stat: Dictionary = _run_suite_and_report(test_cls, failure_reports)
		if suite_stat.get("is_ok", false):
			passed_domains += 1
		passed_assertions += int(suite_stat.get("passed", 0))
		total_assertions += int(suite_stat.get("total", 0))

	_print_final_summary(passed_domains, total_domains, passed_assertions, total_assertions, failure_reports, initial_orphan_count)
