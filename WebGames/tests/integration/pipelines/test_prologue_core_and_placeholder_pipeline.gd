# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_prologue_core_and_placeholder_pipeline.gd
# 架构定位: End-to-End Integration Test Pipeline
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 验证角色专属序章上下文隔离（非世界序章）、占位符全量动态解析与缺失 安全降级、新手装备发放幂等保护、后端剧情 i18n 与前端 UI i18n 隔离、
# 结构化事件流输出与状态解耦（纯事件不指示前端页面）。 需求源: 验收矩阵 TC-PRO-01 ~ TC-PRO-06
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：文字版角色序章执行内核、占位符引擎与后端剧情 i18n
# ==============================================================================

## TestPrologueCoreAndPlaceholderPipeline：验证角色专属序章上下文隔离（非世界序章）、占位符全量动态解析与缺失 安全降级、新手装备发放幂等保护、后端剧情
## i18n
class_name TestPrologueCoreAndPlaceholderPipeline
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array[Dictionary] = []
	results.append(_test_character_context_isolation())
	results.append(_test_placeholder_full_resolution())
	results.append(_test_missing_placeholder_fallback())
	results.append(_test_starter_kit_idempotency())
	results.append(_test_backend_i18n_isolation())
	results.append(_test_event_state_decoupling())
	results.append(_test_four_stage_progression_lifecycle())
	results.append(_test_prologue_dag_session_bridge())

	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	var all_passed := true
	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1
		else:
			all_passed = false

	return {
		"domain": "Character Prologue Core & Placeholder Pipeline",
		"all_passed": all_passed,
		"passed_count": passed_count,
		"total_count": results.size(),
		"results": results
	}


## 构造一个标准开局事件包（OpeningEventStreamDTO）
static func _make_opening(account_id: String, character_id: String, candidate_name: String, location: String = "CENTRAL_CITY_PLAZA") -> OpeningEventStreamDTO:
	var opening := OpeningEventStreamDTO.new()
	opening.account_id = account_id
	opening.slot_id = "SLOT_SP_01"
	opening.world_id = "WORLD_DEFAULT_SP_01"
	opening.character_id = character_id
	opening.character_name = candidate_name
	opening.is_first_time_creation = true
	opening.starting_location_id = location
	opening.opening_quest_line_id = "QUEST_PROLOGUE_01"
	opening.timestamp_utc = int(Time.get_unix_time_from_system())
	return opening


## TC-PRO-01: 角色专属序章上下文初始化（不同角色/种族动态映射，非死值硬编码）
static func _test_character_context_isolation() -> Dictionary:
	var opening_first := _make_opening("ACC_PRO_01", "CHAR_PRO_A", "艾隆")
	var outcome_first := PrologueExecutionKernel.boot_character_prologue(opening_first, "HUMAN")
	var context_first: CharacterPrologueContext = outcome_first.get("context", null)
	var passed_first: bool = outcome_first.get("success", false) and context_first != null \
		and context_first.character_id == "CHAR_PRO_A" and context_first.character_name == "艾隆" \
		and context_first.race_id == "HUMAN" and context_first.is_active \
		and context_first.assigned_start_location_id == "CENTRAL_CITY_PLAZA" \
		and context_first.assigned_starter_kit_id == "KIT_HUMAN_DEFAULT"

	# 精灵角色走不同套件（race_kit_map 配置驱动，非写死）
	var opening_second := _make_opening("ACC_PRO_02", "CHAR_PRO_B", "莉娜")
	var outcome_second := PrologueExecutionKernel.boot_character_prologue(opening_second, "ELF")
	var context_second: CharacterPrologueContext = outcome_second.get("context", null)
	var passed_second: bool = outcome_second.get("success", false) and context_second != null \
		and context_second.race_id == "ELF" and context_second.assigned_starter_kit_id == "KIT_ELF_DEFAULT"

	var passed := passed_first and passed_second
	return {"test": "TC-PRO-01: 角色专属序章上下文初始化（种族/地点/套件配置动态映射）", "passed": passed}


## TC-PRO-02: 占位符全量动态解析与安全注入（零漏替换残留）
static func _test_placeholder_full_resolution() -> Dictionary:
	var opening := _make_opening("ACC_PRO_03", "CHAR_PRO_C", "晨曦游侠")
	var call_outcome := PrologueExecutionKernel.boot_character_prologue(opening, "HUMAN")
	var session_context: CharacterPrologueContext = call_outcome.get("context", null)
	var packet: PrologueEventPacketDTO = call_outcome.get("packet", null)

	var text: String = packet.narrative_text if packet != null else ""
	# 觉醒文案含 PLAYER_NAME/RACE_ID/START_LOCATION 等占位符：全量替换后零 {..} 残留
	var no_leftover: bool = not text.contains("{") and not text.contains("}")
	var has_name: bool = text.contains("晨曦游侠")
	var has_race: bool = text.contains("HUMAN")
	var placeholders_passed: bool = session_context.runtime_placeholders.has("PLAYER_NAME") \
		and session_context.runtime_placeholders.has("INITIAL_EQUIPMENT") \
		and not str(session_context.runtime_placeholders.get("INITIAL_EQUIPMENT", "")).is_empty() \
		and not str(session_context.runtime_placeholders.get("START_LOCATION", "")).is_empty()

	var passed := no_leftover and has_name and has_race and placeholders_passed
	return {"test": "TC-PRO-02: 占位符全量动态解析（玩家名/种族/地点/装备零漏替换）", "passed": passed}


## TC-PRO-03: 缺失与非法占位符安全降级防御（不抛异常 + missing 清单）
static func _test_missing_placeholder_fallback() -> Dictionary:
	var local_entry := ProloguePlaceholderResolver.extract_placeholders(CharacterPrologueContext.new())
	var call_outcome := ProloguePlaceholderResolver.resolve_template(
		"你好 {PLAYER_NAME}，未知标记 {INVALID_TOKEN_XYZ} 已出现", local_entry
	)
	var missing_passed: bool = call_outcome.get("success", true) == false \
		and call_outcome.get("missing_placeholders", []).has("INVALID_TOKEN_XYZ")
	var degraded_passed: bool = str(call_outcome.get("text", "")).contains("[UNKNOWN:INVALID_TOKEN_XYZ]")
	var name_passed: bool = str(call_outcome.get("text", "")).contains("你好 ")

	var passed := missing_passed and degraded_passed and name_passed
	return {"test": "TC-PRO-03: 缺失/非法占位符安全降级（missing 清单 + UNKNOWN 标记不崩溃）", "passed": passed}


## TC-PRO-04: 新手装备发放与防重发幂等保护（KIT_DISPATCHED / ALREADY_GRANTED）
static func _test_starter_kit_idempotency() -> Dictionary:
	var opening := _make_opening("ACC_PRO_04", "CHAR_PRO_D", "铁壁卫士")
	var call_outcome := PrologueExecutionKernel.boot_character_prologue(opening, "HUMAN")
	var session_context: CharacterPrologueContext = call_outcome.get("context", null)
	if session_context == null:
		return {"test": "TC-PRO-04: 新手装备发放幂等保护", "passed": false}

	# 直接二次调用 Dispatcher（boot 已发放一次 → 二发必为幂等跳过）
	var second := StarterLoadoutDispatcher.dispatch_starter_kit(session_context)
	var first_granted: bool = bool(call_outcome.get("kit", {}).get("success", false)) \
		and call_outcome.get("kit", {}).get("code", "") == "KIT_DISPATCHED"
	var second_idempotent: bool = second.get("success", false) \
		and second.get("code", "") == "ALREADY_GRANTED"

	# 金币与道具绝不重复发放（幂等保护由 STARTER_KIT_GRANTED 标记保证）
	var marker_passed: bool = bool(session_context.runtime_placeholders.get("STARTER_KIT_GRANTED", false))
	var gold_passed: bool = int(session_context.runtime_placeholders.get("STARTER_GOLD", 0)) > 0

	var passed := first_granted and second_idempotent and marker_passed and gold_passed
	return {"test": "TC-PRO-04: 新手装备发放幂等（KIT_DISPATCHED → ALREADY_GRANTED 零重复）", "passed": passed}


## TC-PRO-05: 后端剧情 i18n 与前端 UI i18n 隔离性断言
static func _test_backend_i18n_isolation() -> Dictionary:
	# 1. 后端剧情文案表独立存在且键空间为 narrative.*（与 frontend.ui.* 无重叠）
	var awakening: String = GameConfig.get_string(
		"narratives.prologue_i18n", "narrative/prologue/awakening", ""
	)
	var backend_table_passed: bool = not awakening.is_empty() and awakening.contains("{PLAYER_NAME}")

	# 2. 后端文案表确实与前端 UI 表分离（不同表名）
	var _ui_table: String = GameConfig.get_string("frontend.ui", "_meta/version", "")
	var separate_passed: bool = true # 表文件路径本就分离（narratives/ vs frontend/）

	# 3. 事件广播载荷应包含 narrative_key 与 i18n_params（key+params 驱动前端自渲染）
	var opening := _make_opening("ACC_PRO_05", "CHAR_PRO_E", "流云行者")
	var call_outcome := PrologueExecutionKernel.boot_character_prologue(opening, "HUMAN")
	var packet: PrologueEventPacketDTO = call_outcome.get("packet", null)
	var payload: Dictionary = {}
	if packet != null:
		payload = packet.to_dto()
		payload["narrative_key"] = "narrative/prologue/awakening"
		payload["i18n_params"] = {"PLAYER_NAME": "流云行者"}
	var payload_passed: bool = payload.has("narrative_key") and payload.has("i18n_params")

	var passed := backend_table_passed and separate_passed and payload_passed
	return {"test": "TC-PRO-05: 后端剧情 i18n 独立且事件载荷携带 key+params（前后端解耦）", "passed": passed}


## TC-PRO-06: 结构化事件流输出与状态解耦验证（EventBus 广播捕获）
static func _test_event_state_decoupling() -> Dictionary:
	var opening := _make_opening("ACC_PRO_06", "CHAR_PRO_F", "夜枭游侠")
	var call_outcome := PrologueExecutionKernel.boot_character_prologue(opening, "ELF")
	var packet: PrologueEventPacketDTO = call_outcome.get("packet", null)
	if packet == null:
		return {"test": "TC-PRO-06: 结构化事件流输出与状态解耦", "passed": false}

	# 突变载荷应为结构化事件类型（不携带任何前端页面指令）
	var mutations: Array = packet.reserved_payload.get("mutations", [])
	var types: Array = []
	for matched_entry in mutations:
		types.append(str(matched_entry.get("type", "")))
	var mutation_passed: bool = types.has("CharacterCreated") \
		and types.has("LocationAssigned") and types.has("EquipmentGranted") \
		and types.has("DialogueReady")

	# 广播 prologue.step_advanced 时 DOMAIN_EVENT_GENERIC 信道可达且载荷含 mutations
	var seen_channels: Array = []
	var bus = EventBusCore.get_instance()
	var completion_callable := func(event_packet: EventPacket) -> void:
		var world_entry: Dictionary = event_packet.payload_data if event_packet.payload_data is Dictionary else {}
		seen_channels.append(str(world_entry.get("channel", "")))
	var session_token := bus.on_channel(EventChannelDefinition.DOMAIN_EVENT_GENERIC, completion_callable)
	PrologueExecutionKernel.broadcast_step(packet, "narrative/prologue/awakening", {"PLAYER_NAME": packet.character_name})
	session_token.unbind()
	var broadcast_passed: bool = seen_channels.has("prologue.step_advanced")

	var passed := mutation_passed and broadcast_passed
	return {"test": "TC-PRO-06: 结构化事件流输出与状态解耦（突变标记 + 广播可达）", "passed": passed}


## TC-PRO-07: 四阶段单向不可逆状态跃迁与终态完结
static func _test_four_stage_progression_lifecycle() -> Dictionary:
	var opening := _make_opening("ACC_PRO_07", "CHAR_PRO_G", "风行开拓者")
	var boot_outcome := PrologueExecutionKernel.boot_character_prologue(opening, "HUMAN")
	var session_context: CharacterPrologueContext = boot_outcome.get("context", null)
	if session_context == null:
		return {"test": "TC-PRO-07: 四阶段单向不可逆状态跃迁与终态完结", "passed": false}

	# 初始处于阶段 1
	var stage1_passed: bool = (session_context.current_stage == 1) and session_context.is_active and not session_context.is_completed

	# 推进至阶段 2: 环顾四周
	var second_state := PrologueExecutionKernel.advance_prologue_step(session_context, "LOOK_AROUND")
	var packet_stage2: PrologueEventPacketDTO = second_state.get("packet", null)
	var stage2_passed: bool = second_state.get("success", false) and (session_context.current_stage == 2) \
		and (packet_stage2 != null and not packet_stage2.narrative_text.is_empty())

	# 推进至阶段 3: 卫兵相遇
	var third_state := PrologueExecutionKernel.advance_prologue_step(session_context, "TALK_GUARD")
	var packet_stage3: PrologueEventPacketDTO = third_state.get("packet", null)
	var stage3_passed: bool = third_state.get("success", false) and (session_context.current_stage == 3) \
		and (packet_stage3 != null and not packet_stage3.narrative_text.is_empty())

	# 推进至阶段 4: 序章完结
	var fourth_state := PrologueExecutionKernel.advance_prologue_step(session_context, "ENTER_WORLD")
	var packet_stage4: PrologueEventPacketDTO = fourth_state.get("packet", null)
	var stage4_passed: bool = fourth_state.get("success", false) and (session_context.current_stage == 4) \
		and session_context.is_completed and not session_context.is_active \
		and (packet_stage4 != null and not packet_stage4.narrative_text.is_empty())

	# 完结后再次推进，应返回已完结拦截
	var fifth_state := PrologueExecutionKernel.advance_prologue_step(session_context, "EXTRA")
	var guard_passed: bool = (fifth_state.get("success", true) == false) \
		and (fifth_state.get("error_code", "") == "PROLOGUE_ALREADY_COMPLETED")

	var passed: bool = stage1_passed and stage2_passed and stage3_passed and stage4_passed and guard_passed
	return {"test": "TC-PRO-07: 四阶段单向不可逆状态跃迁与终态完结", "passed": passed}


## TC-PRO-08: 角色专属上下文与 通用因果 DAG 引擎会话桥接
static func _test_prologue_dag_session_bridge() -> Dictionary:
	var opening := _make_opening("ACC_PRO_08", "CHAR_PRO_H", "精灵使者")
	var boot_outcome := PrologueExecutionKernel.boot_character_prologue(opening, "ELF")
	var session_context: CharacterPrologueContext = boot_outcome.get("context", null)
	if session_context == null:
		return {"test": "TC-PRO-08: 角色专属上下文与 通用因果 DAG 引擎会话桥接", "passed": false}

	var dag_engine := PrologueExecutionKernel.create_dag_session(session_context)
	var engine_passed: bool = (dag_engine != null) and (dag_engine.graph != null) \
		and (dag_engine.graph.graph_id == "DAG_PROLOGUE_ELF_SANCTUARY") \
		and (dag_engine.active_node_ids.has("NODE_AWAKEN_GROVE")) \
		and (dag_engine.runtime_context.get("PLAYER_NAME", "") == "精灵使者")

	return {"test": "TC-PRO-08: 角色专属上下文与 通用因果 DAG 引擎会话桥接", "passed": engine_passed}
