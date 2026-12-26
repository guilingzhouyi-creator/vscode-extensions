# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_zero_mod_fail_closed_pipeline.gd
# 架构定位: Integration Test Pipeline / Zero-MOD Fail-Closed Guard
# 依赖与触发: 上游: TestRegistry | 下游: GameConfig, ModPrecheckAndAdaptationSolver,
# GameModeRoutingSolver, WorldCharacterCreationOrchestrator, PrologueExecutionKernel,
# WorldGatewayFSM, WorldGatewayView
# 职责说明: 验证纯引擎基座在零 MOD 与纯扩展包（无基础/全转化包）状态下的全域 Fail-Closed 拦截契约（ERR_NO_BASE_CONTENT_MOD）及网关 UI 缺包横幅表现。
# 退出语义与设计依据: 退出码: 返回全量断言结果 | 设计依据: 阶段验收矩阵 (TC-ZMF-01 ~ TC-ZMF-05)
# ==============================================================================

## TestZeroModFailClosedPipeline：零 MOD 严格 Fail-Closed 与缺包 UI 防御集成测试套件
class_name TestZeroModFailClosedPipeline
extends TestCase

const WorldGatewayViewScript = preload("res://frontend/views/world_gateway/world_gateway_view.gd")
const WorldGatewayScene = preload("res://frontend/views/world_gateway/world_gateway_view.tscn")

## 执行零 MOD Fail-Closed 全量回归测试
static func run_all_tests() -> Dictionary:
	TestCase.unmount_mod_overlay_for_test()
	var results: Array[Dictionary] = []
	results.append(test_zero_mod_clean_engine_baseline())
	results.append(test_empty_and_addon_only_precheck_rejected())
	results.append(test_zero_mod_default_world_routing_rejected())
	results.append(test_zero_mod_creation_and_prologue_fail_closed())
	results.append(test_zero_mod_gateway_selection_and_ui_banner())
	TestCase.unmount_mod_overlay_for_test()
	return TestCase.pack_results("零 MOD 严格 Fail-Closed 全流程验证流水线", results)

## TC-ZMF-01: 纯引擎基础实现不含任何硬编码卡拉尔剧情、物品或 DAG 图元
static func test_zero_mod_clean_engine_baseline() -> Dictionary:
	TestCase.unmount_mod_overlay_for_test()
	var has_overlay: bool = GameConfig.has_active_mod_overlay()
	var items_mapping: Dictionary = GameConfig.get_dict("domains.items", "items", {})
	var mod_override_items: Array = GameConfig.get_array("items.mod_overrides", "items", [])
	var dag_mapping: Dictionary = GameConfig.get_dict("narratives.prologue_dag_catalog", "dag_graphs", {})
	var worlds_mapping: Dictionary = GameConfig.get_dict("domains.world_gateway", "worlds_catalog", {})
	var kalar_dag: Variant = PrologueDagRegistry.get_graph_by_id("DAG_PROLOGUE_HUMAN_CAPITAL")

	var is_passed: bool = not has_overlay
	is_passed = assert_false(items_mapping.has("KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD"), "TC-ZMF-01A: 纯引擎不得预置卡拉尔物品") and is_passed
	is_passed = assert_true(mod_override_items.is_empty(), "TC-ZMF-01A2: 纯引擎 items.mod_overrides 必须为空") and is_passed
	is_passed = assert_true(dag_mapping.is_empty(), "TC-ZMF-01B: 未挂MOD时序章DAG图谱目录必须为空") and is_passed
	is_passed = assert_true(worlds_mapping.is_empty(), "TC-ZMF-01C: 未挂MOD时网关默认世界目录必须为空") and is_passed
	is_passed = assert_true(kalar_dag == null, "TC-ZMF-01D: 未挂MOD不得解析到 DAG_PROLOGUE_HUMAN_CAPITAL") and is_passed
	return make_result("TC-ZMF-01: 纯引擎基座零硬编码世界观与 DAG 空载核验", is_passed)

## TC-ZMF-02: 空包与仅含量 CONTENT_ADDON 包预检返回 ERR_NO_BASE_CONTENT_MOD
static func test_empty_and_addon_only_precheck_rejected() -> Dictionary:
	var empty_outcome := ModPrecheckAndAdaptationSolver.precheck_and_adapt_mod_list([], ["*"])
	var empty_passed: bool = not bool(empty_outcome.get("success", true)) \
		and str(empty_outcome.get("error_code", "")) == "ERR_NO_BASE_CONTENT_MOD"

	var addon_only := {
		"pack_id": "mod_pure_addon_zmf",
		"pack_name": "无基座纯扩展包",
		"version": "1.0.0",
		"author": "ZeroGuardTest",
		"pack_profile": "CONTENT_ADDON",
		"custom_traits": {
			"ZMF_EXTRA_TRAIT": {"name": "附加特质", "type": "POSITIVE", "cost": 1, "desc": "仅附加定义"}
		},
		"paired_presets": []
	}
	var addon_outcome := ModPrecheckAndAdaptationSolver.precheck_and_adapt_mod_list([addon_only], ["mod_pure_addon_zmf"])
	var addon_passed: bool = not bool(addon_outcome.get("success", true)) \
		and str(addon_outcome.get("error_code", "")) == "ERR_NO_BASE_CONTENT_MOD"

	var is_passed: bool = empty_passed and addon_passed
	return make_result("TC-ZMF-02: 空MOD栈与无基础包纯Addon预检 Fail-Closed 阻断", is_passed, {
		"empty_code": empty_outcome.get("error_code", ""),
		"addon_code": addon_outcome.get("error_code", "")
	})

## TC-ZMF-03: 零 MOD 状态网关默认世界解析确定拒绝 ERR_NO_BASE_CONTENT_MOD
static func test_zero_mod_default_world_routing_rejected() -> Dictionary:
	TestCase.unmount_mod_overlay_for_test()
	var route_outcome := GameModeRoutingSolver.resolve_mode_entry(
		"ACC_ZMF_ROUTE_01",
		WorldGatewayModel.GameMode.SINGLE_PLAYER,
		{},
		[],
		{}
	)
	var is_passed: bool = not route_outcome.success and route_outcome.error_code == "ERR_NO_BASE_CONTENT_MOD"
	return make_result("TC-ZMF-03: 零 MOD 默认世界解析阻断 ERR_NO_BASE_CONTENT_MOD", is_passed, {
		"error_code": route_outcome.error_code
	})

## TC-ZMF-04: 零 MOD 权威创角、序章启动与新手套件发放全线 Fail-Closed
static func test_zero_mod_creation_and_prologue_fail_closed() -> Dictionary:
	TestFullChainBackendHelper.setup_env()
	TestCase.unmount_mod_overlay_for_test()

	var world_id := "WORLD_ZMF_ISOLATED_01"
	var world := WorldInstance.new(world_id)
	WorldArchiveRepository.get_instance().save_world(world)

	var create_request := AuthoritativeCharacterCreationRequestDTO.new()
	create_request.account_id = "ACC_ZMF_CHAR"
	create_request.world_id = world_id
	create_request.slot_id = 1
	create_request.character_name = "ZeroTester"
	create_request.request_seed = 1024

	var character_outcome := WorldCharacterCreationOrchestrator.create_character_authoritative(create_request, null, {})
	var character_blocked: bool = not bool(character_outcome.get("success", true)) \
		and str(character_outcome.get("error_code", "")) == "ERR_NO_BASE_CONTENT_MOD"

	var opening := OpeningEventStreamDTO.new()
	opening.account_id = "ACC_ZMF_CHAR"
	opening.character_id = "CHAR_ZMF_01"
	opening.character_name = "ZeroTester"
	opening.race_id = "HUMAN"
	opening.world_id = world_id

	var prologue_outcome := PrologueExecutionKernel.boot_character_prologue(opening, "HUMAN", {})
	var prologue_blocked: bool = not bool(prologue_outcome.get("success", true)) \
		and str(prologue_outcome.get("error_code", "")) == "ERR_NO_BASE_CONTENT_MOD"

	var path_context := CharacterPrologueContext.new()
	path_context.account_id = "ACC_ZMF_CHAR"
	path_context.character_id = "CHAR_ZMF_01"
	path_context.race_id = "HUMAN"
	var kit_outcome := StarterLoadoutDispatcher.dispatch_starter_kit(path_context, {})
	var kit_blocked: bool = not bool(kit_outcome.get("success", true)) \
		and str(kit_outcome.get("error_code", "")) == "ERR_NO_BASE_CONTENT_MOD"

	TestFullChainBackendHelper.teardown_env()
	TestCase.unmount_mod_overlay_for_test()
	var is_passed: bool = character_blocked and prologue_blocked and kit_blocked
	return make_result("TC-ZMF-04: 零 MOD 权威创角/序章启动/套件发放 Fail-Closed", is_passed, {
		"char_error": character_outcome.get("error_code", ""),
		"prologue_error": prologue_outcome.get("error_code", ""),
		"kit_error": kit_outcome.get("error_code", "")
	})

## TC-ZMF-05: 网关空选择阻断与 WorldGatewayView 缺少基础 MOD 横幅锁定状态渲染
static func test_zero_mod_gateway_selection_and_ui_banner() -> Dictionary:
	var fsm := WorldGatewayFSM.new("ACC_ZMF_GW_01")
	fsm.enter_gateway()
	var empty_selection := fsm.set_mod_selection([])
	var fsm_blocked: bool = not bool(empty_selection.get("success", true)) \
		and str(empty_selection.get("error_code", "")) == "ERR_NO_BASE_CONTENT_MOD"

	var view: WorldGatewayViewScript = WorldGatewayScene.instantiate() as WorldGatewayViewScript
	var tree_root := (Engine.get_main_loop() as SceneTree).root
	tree_root.add_child(view)
	if not view.is_node_ready():
		view.notification(Node.NOTIFICATION_READY)
	view.apply_snapshot({
		"base_content_mod_ready": false,
		"worlds": [],
		"realms": []
	})
	var is_create_disabled: bool = view.create_world_btn != null and view.create_world_btn.disabled
	var has_banner_text: bool = view.base_mod_banner_label != null and not view.base_mod_banner_label.text.is_empty()
	view.free()

	var is_passed: bool = fsm_blocked and is_create_disabled and has_banner_text
	return make_result("TC-ZMF-05: 网关零选阻断与 WorldGatewayView 缺包禁止建档表现", is_passed, {
		"fsm_code": empty_selection.get("error_code", ""),
		"btn_disabled": is_create_disabled
	})
