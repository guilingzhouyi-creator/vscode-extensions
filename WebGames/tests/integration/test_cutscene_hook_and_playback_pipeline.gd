# ==============================================================================
# 模块归属: 集成测试层 (Integration · 全域非阻塞CG视频播放与剧情通用Hook流水线)
# 文件路径: res://tests/integration/test_cutscene_hook_and_playback_pipeline.gd
# 架构定位: Integration Test Suite / End-to-End Pipeline Harness
# 依赖与触发: 上游: TestRegistry | 下游: CutsceneRequestDTO, CutsceneAsyncLoader, CutsceneHookRegistry,
# CutsceneOrchestrator, CutscenePlayerView, NarrativeDagExecutionEngine
# 职责说明: 全域非阻塞 CG 视频播放与剧情通用 Hook 引擎端到端验收集成测试套件； 全面断言参数化 DTO、非阻塞流式装载、LRU 缓存、Hook 路由拦截、长按跳过互锁、
# 无艺术资产时的文字替补演播（Text Fallback）与主线程纯通用调用流程。
# 退出语义与设计依据: 退出码: 返回全量断言结果 | 设计依据: 阶段验收测试矩阵规约与卡拉尔架构解耦契约
# ==============================================================================

## TestCutsceneHookAndPlaybackPipeline：全域非阻塞 CG 视频播放与剧情通用 Hook 引擎端到端验收集成测试套件； 全面断言参数化 DTO、非阻塞流式装载、L
class_name TestCutsceneHookAndPlaybackPipeline
extends TestCase

const CutscenePresenterClass = preload("res://frontend/presentation/common/cutscene_presenter.gd")

# ==============================================================================
# 一、测试套件总入口与环境重置
# ==============================================================================

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_tc_cs_01_request_dto_parameters_and_duplication())
	results.append(test_tc_cs_02_async_loader_nonblocking_and_lru_cache())
	results.append(test_tc_cs_03_hook_registry_and_narrative_interception())
	results.append(test_tc_cs_04_orchestrator_lifecycle_and_skip_interlock())
	results.append(test_tc_cs_05_player_view_and_presenter_integration())
	results.append(test_tc_cs_06_zero_hardcoding_and_architecture_closure())

	return pack_results("Cutscene Hook & Playback Pipeline", results)

# ==============================================================================
# 二、核心测试场景 (TC-CS-01 ~ TC-CS-06)
# ==============================================================================

## TC-CS-01: 参数化 CutsceneRequestDTO 默认值、序列化与深拷贝自检
static func test_tc_cs_01_request_dto_parameters_and_duplication() -> Dictionary:
	var request_envelope := CutsceneRequestDTO.new()
	var default_passed: bool = request_envelope.skippable == true \
		and is_equal_approx(request_envelope.skip_hold_duration_sec, 0.3) \
		and is_equal_approx(request_envelope.fade_in_sec, 0.5) \
		and is_equal_approx(request_envelope.fade_out_sec, 0.5) \
		and request_envelope.auto_pause_world == true \
		and request_envelope.hide_hud == true \
		and request_envelope.audio_bus == "BGM" \
		and is_equal_approx(request_envelope.duration_sec, 3.0) \
		and request_envelope.is_placeholder == false

	# 自定义参数覆盖与序列化
	request_envelope.cutscene_id = "cs_boss_intro"
	request_envelope.video_path = "res://assets/media/cutscenes/boss_intro.ogv"
	request_envelope.volume_linear = 0.8
	request_envelope.audio_bus = "Cutscene"
	request_envelope.is_placeholder = true
	request_envelope.placeholder_title = "Boss Intro Scene"
	request_envelope.placeholder_text = "巨龙在深渊边缘咆哮..."
	request_envelope.context_payload = {"quest_id": "q101", "boss_name": "Dragon"}

	var mapping_data := request_envelope.to_dict()
	var restored := CutsceneRequestDTO.from_dict(mapping_data)
	var restore_passed: bool = restored.cutscene_id == "cs_boss_intro" \
		and restored.audio_bus == "Cutscene" \
		and is_equal_approx(restored.volume_linear, 0.8) \
		and restored.is_placeholder == true \
		and restored.placeholder_title == "Boss Intro Scene" \
		and restored.placeholder_text == "巨龙在深渊边缘咆哮..." \
		and restored.context_payload.get("boss_name", "") == "Dragon"

	var dup := request_envelope.duplicate_request()
	var dup_passed: bool = (dup != request_envelope) and (dup.cutscene_id == request_envelope.cutscene_id) \
		and (dup.placeholder_title == request_envelope.placeholder_title)

	var passed: bool = default_passed and restore_passed and dup_passed
	return make_result("TC-CS-01: 参数化 CutsceneRequestDTO 默认值与深拷贝自检", passed, {
		"default_ok": default_passed,
		"restore_ok": restore_passed,
		"dup_ok": dup_passed
	})

## TC-CS-02: 异步加载器非阻塞流式装载、LRU 定容淘汰与无物理文件优雅降级
static func test_tc_cs_02_async_loader_nonblocking_and_lru_cache() -> Dictionary:
	var loader := CutsceneAsyncLoader.new()
	loader.set_deterministic_mode(true)
	loader.set_cache_capacity(2)

	# 1. 异步装载请求仿真
	var callback_called: Array[bool] = [false]
	var task_id := loader.request_load("res://assets/video/test1.ogv", 1, func(_call_outcome: Resource):
		callback_called[0] = true
	)
	var task_passed: bool = (task_id >= 0) and callback_called[0]
	var ready_passed: bool = loader.is_resource_ready("res://assets/video/test1.ogv")

	# 2. LRU 缓存定容淘汰测试 (容量=2, 存入 3 个)
	loader.request_load("res://assets/video/test2.ogv")
	loader.request_load("res://assets/video/test3.ogv")

	var test1_evicted: bool = not loader.is_resource_ready("res://assets/video/test1.ogv")
	var test2_kept: bool = loader.is_resource_ready("res://assets/video/test2.ogv")
	var test3_kept: bool = loader.is_resource_ready("res://assets/video/test3.ogv")
	var lru_passed: bool = test1_evicted and test2_kept and test3_kept

	# 3. 生产模式无艺术资源时优雅降级为文字替补（不悬挂卡死）
	loader.set_deterministic_mode(false)
	var fallback_called: Array[bool] = [false]
	var fallback_outcome: Array[Resource] = [Resource.new()]
	loader.request_load("res://nonexistent/mock_video.ogv", 1, func(call_outcome: Resource):
		fallback_called[0] = true
		fallback_outcome[0] = call_outcome
	)
	var fallback_passed: bool = fallback_called[0] and (fallback_outcome[0] == null) \
		and loader.get_last_error_code("res://nonexistent/mock_video.ogv") == CutsceneAsyncLoader.ERR_MEDIA_MISSING

	# 4. 任务取消自检（真实 res:// 线程任务处于 LOADING 时可被 cancel_task 终止并清理线程槽位）
	var cancel_task_id := loader.request_load("res://icon.svg")
	var cancel_passed: bool = loader.cancel_task(cancel_task_id) \
		and loader.get_task_status(cancel_task_id) == CutsceneAsyncLoader.STATUS_CANCELLED
	var _drain_cancelled: Variant = ResourceLoader.load_threaded_get("res://icon.svg")

	loader.clear_cache_and_tasks()
	var passed: bool = task_passed and ready_passed and lru_passed and fallback_passed and cancel_passed
	return make_result("TC-CS-02: 异步加载器非阻塞装载与 LRU 缓存定容淘汰", passed, {
		"task_ok": task_passed,
		"ready_ok": ready_passed,
		"lru_ok": lru_passed,
		"fallback_ok": fallback_passed,
		"cancel_ok": cancel_passed
	})

## TC-CS-03: Hook 注册表对剧情 DAG 节点的拦截解算与防重复放映
static func test_tc_cs_03_hook_registry_and_narrative_interception() -> Dictionary:
	var registry := CutsceneHookRegistry.new()

	# 1. 注册资产清单（含文字替补元数据）
	var manifest := CutsceneManifestDTO.new()
	manifest.cutscene_id = "cs_prologue"
	manifest.video_resource_path = "res://assets/video/prologue.ogv"
	manifest.default_audio_bus = "BGM"
	manifest.default_skippable = true
	manifest.is_placeholder = true
	manifest.placeholder_title = "序章觉醒演播"
	manifest.placeholder_text = "【文字替补】天穹之上泛起赤色微光..."
	registry.register_manifest(manifest)

	# 2. 注册前置 Hook
	registry.register_hook({
		"hook_id": "h_prologue_pre",
		"trigger_type": CutsceneHookRegistry.TRIGGER_NARRATIVE_NODE_PRE,
		"target_filter": {"dag_id": "dag_main", "node_id": "node_entry"},
		"cutscene_id": "cs_prologue",
		"override_params": {"fade_in_sec": 1.0, "play_once_per_save": true}
	})

	# 3. 匹配拦截并解析参数
	var request_envelope := registry.match_narrative_hook("dag_main", "node_entry", true)
	var match_passed: bool = request_envelope != null \
		and request_envelope.cutscene_id == "cs_prologue" \
		and is_equal_approx(request_envelope.fade_in_sec, 1.0) \
		and request_envelope.is_placeholder == true \
		and request_envelope.placeholder_title == "序章觉醒演播"

	# 4. play_once_per_save 防重复拦截
	registry.mark_cutscene_viewed("cs_prologue")
	var request_second := registry.match_narrative_hook("dag_main", "node_entry", true)
	var repeat_blocked: bool = (request_second == null)

	# 5. 未匹配节点回退
	var request_unmatched := registry.match_narrative_hook("dag_main", "node_other", true)
	var unmatched_passed: bool = (request_unmatched == null)

	var passed: bool = match_passed and repeat_blocked and unmatched_passed
	return make_result("TC-CS-03: Hook 注册表对剧情 DAG 节点的拦截解算与防重复放映", passed, {
		"match_ok": match_passed,
		"repeat_blocked": repeat_blocked,
		"unmatched_ok": unmatched_passed
	})

## TC-CS-04: 主线程通用调用 (play_by_id / parse_and_play) 与生命周期流转
static func test_tc_cs_04_orchestrator_lifecycle_and_skip_interlock() -> Dictionary:
	var orchestrator := CutsceneOrchestrator.new()
	var loader := CutsceneAsyncLoader.get_instance()
	loader.set_deterministic_mode(true)

	var completed_called: Array[bool] = [false]
	var skipped_called: Array[bool] = [false]

	# 1. 主线程快速调用 play_cutscene
	var request_envelope := CutsceneRequestDTO.new()
	request_envelope.cutscene_id = "cs_sim_test"
	request_envelope.video_path = "res://assets/video/sim.ogv"
	request_envelope.duration_sec = 10.0
	request_envelope.skippable = true
	request_envelope.on_completed = func():
		completed_called[0] = true
	request_envelope.on_skipped = func():
		skipped_called[0] = true

	var start_outcome := orchestrator.play_cutscene(request_envelope)
	var start_passed: bool = bool(start_outcome.get("success", false)) and orchestrator.is_playing()

	# 2. 确定性步进更新
	orchestrator.step_simulation(5.0)
	var state := orchestrator.get_playback_state()
	var step_passed: bool = is_equal_approx(state.current_time_sec, 5.0)

	# 3. 玩家主动跳过
	var skip_success: bool = orchestrator.skip_cutscene()
	var skip_passed: bool = skip_success and skipped_called[0] and not orchestrator.is_playing()

	# 4. 主线程纯通用字典解析播放 (parse_and_play)
	var parse_play_outcome := orchestrator.parse_and_play({
		"cutscene_id": "cs_generic_payload",
		"duration_sec": 4.0,
		"is_placeholder": true,
		"placeholder_title": "Generic Scene",
		"skippable": true
	})
	var parse_passed: bool = bool(parse_play_outcome.get("success", false)) and orchestrator.is_playing()
	orchestrator.step_simulation(5.0) # 步进超长自然完结
	var auto_finish_passed: bool = not orchestrator.is_playing()

	var passed: bool = start_passed and step_passed and skip_passed and parse_passed and auto_finish_passed
	return make_result("TC-CS-04: 主线程通用调用与生命周期流转", passed, {
		"start_ok": start_passed,
		"step_ok": step_passed,
		"skip_ok": skip_passed,
		"parse_ok": parse_passed,
		"auto_finish_ok": auto_finish_passed
	})

## TC-CS-05: 表现层视口装配、文字替补演播驱动与字幕快照单向注入
static func test_tc_cs_05_player_view_and_presenter_integration() -> Dictionary:
	var view := CutscenePlayerView.new()
	var presenter := CutscenePresenterClass.new()
	presenter.bind_view(view)

	var finish_called: Array[bool] = [false]
	var skip_called: Array[bool] = [false]
	presenter.configure_orchestration(
		func(_path: String) -> Resource: return null,
		func(): finish_called[0] = true,
		func(): skip_called[0] = true
	)

	# 1. 模拟收到全域开始播放事件（无艺术物理资源，触发文字替补演示）
	presenter.handle_cutscene_started({
		"cutscene_id": "cs_ui_placeholder",
		"is_placeholder": true,
		"placeholder_title": "序章测试演播",
		"placeholder_text": "晨星闪烁，守护者的长阶前升起了迷雾...",
		"duration_sec": 1.0,
		"skippable": true,
		"skip_prompt_text": "[ESC / Space] 跳过",
		"audio_bus": "BGM",
		"fade_in_sec": 0.1
	})
	var view_shown: bool = view.visible
	var placeholder_box: Control = view.get_node_or_null("PlaceholderContainer")
	var placeholder_active: bool = placeholder_box != null and placeholder_box.visible

	# 2. 模拟经过 1.2 秒帧推进，断言文字替补演示自动推进至完结并触发信号
	view._process(1.2)
	var placeholder_finished_passed: bool = finish_called[0]

	# 3. 视口清理与解绑
	presenter.unbind_view()
	view.free()

	# 4. 验证 CutsceneEventBridge 经 EventBusCore 全域解耦消费流程（待命零接线契约）
	var bridge := CutsceneEventBridge.new()
	var host := Control.new()
	bridge.attach_host(host)
	var bridge_attached_passed: bool = bridge.is_attached()

	# 经总线广播 cutscene.started
	var bus: EventBusCore = EventBusCore.get_instance()
	bus.emit_domain_event("cutscene.started", {
		"cutscene_id": "cs_eb_test",
		"is_placeholder": true,
		"placeholder_title": "总线桥接测试",
		"duration_sec": 2.0
	})
	var bridge_consuming_passed: bool = bridge.is_consuming() and bridge.get_active_cutscene_id() == "cs_eb_test"
	var dynamic_view_created: bool = bridge.get_active_view() != null

	# 经总线广播 cutscene.finished
	bus.emit_domain_event("cutscene.finished", {"cutscene_id": "cs_eb_test"})
	var bridge_finished_passed: bool = not bridge.is_consuming()

	bridge.detach_all()
	host.free()
	var bridge_clean_passed: bool = not bridge.is_attached()

	var bridge_passed: bool = bridge_attached_passed and bridge_consuming_passed and dynamic_view_created and bridge_finished_passed and bridge_clean_passed
	var passed: bool = view_shown and placeholder_active and placeholder_finished_passed and bridge_passed
	return make_result("TC-CS-05: 表现层视口装配、文字替补演播驱动与总线消费桥接", passed, {
		"view_shown": view_shown,
		"placeholder_active": placeholder_active,
		"placeholder_finished_ok": placeholder_finished_passed,
		"bridge_ok": bridge_passed
	})

## TC-CS-06: 剧情与任务全域零硬编码护栏与架构闭包
static func test_tc_cs_06_zero_hardcoding_and_architecture_closure() -> Dictionary:
	# 1. 验证 NarrativeDagExecutionEngine 挂载了非侵入式 Hook 拦截接口
	var engine := NarrativeDagExecutionEngine.new()
	var interceptor_called: Array[bool] = [false]
	engine.set_hook_interceptor(func(_dag_id: String, _node_id: String, _is_pre: bool):
		interceptor_called[0] = true
	)

	# 2. 构造微型单节点图并执行
	var graph := NarrativeDAGGraphDTO.new()
	graph.dag_id = "test_dag_closure"
	var node := NarrativeDAGNode.new()
	node.node_id = "n_start"
	node.node_type = NarrativeDAGNode.NodeType.START_ENTRY
	graph.nodes["n_start"] = node
	graph.entry_node_id = "n_start"

	engine.initialize_with_graph(graph)
	var pre_interceptor_passed: bool = interceptor_called[0]

	# 3. 验证 CutsceneOrchestrator 单例状态重置安全性
	var orchestrator := CutsceneOrchestrator.get_instance()
	var orchestrator_idle_passed: bool = not orchestrator.is_playing()

	var passed: bool = pre_interceptor_passed and orchestrator_idle_passed
	return make_result("TC-CS-06: 剧情零硬编码拦截与架构闭包", passed, {
		"pre_interceptor_ok": pre_interceptor_passed,
		"orch_idle_ok": orchestrator_idle_passed
	})
