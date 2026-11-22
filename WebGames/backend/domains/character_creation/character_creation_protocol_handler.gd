# ==============================================================================
# 模块归属: 业务领域层 (Domains · 角色创建与序章集群 (Character Creation & Prologue))
# 文件路径: res://backend/domains/character_creation/character_creation_protocol_handler.gd
# 架构定位: Domain Protocol Action Handler
# 依赖与触发: 上游: UnifiedProtocolDispatcher
#   下游: WorldCharacterCreationOrchestrator, PrologueExecutionKernel
# 配置与信号: 契约 config/infrastructure/contracts.json
# 职责说明: 承接并解算创角与序章领域客户端协议动作，分发命途轮盘、权威创角、序章启动、推进与完结移交。
# 退出语义与设计依据: 卡拉尔领域第一性原理 (Inv-SESSION-VAULT-3)
# ==============================================================================

## CharacterCreationProtocolHandler：创角与序章客户端协议动作分发处理器
class_name CharacterCreationProtocolHandler
extends RefCounted

## 解析创角目标槽位数字索引（优先 slot_index，其次提取 slot_id 或网关上下文 selected_slot_id 尾号）
static func _resolve_creation_slot_index(payload_map: Dictionary, gateway: Variant) -> int:
	if payload_map.has("slot_index"):
		return maxi(1, int(payload_map.get("slot_index", 1)))
	var raw_slot_id := str(payload_map.get("slot_id", "")).strip_edges()
	if raw_slot_id.is_empty() and gateway != null and gateway.context != null:
		raw_slot_id = str(gateway.context.selected_slot_id).strip_edges()
	if not raw_slot_id.is_empty():
		var digits := raw_slot_id.trim_prefix("SLOT_").trim_prefix("SLOT_SP_")
		if digits.is_valid_int() and int(digits) >= 1:
			return int(digits)
	return 1

## 分发角色创建阶段客户端协议动作（UI 快照读取、命途预览摇骰、权威创角）
static func dispatch_creation(request: ClientRequestEnvelopeDTO, gateway: Variant) -> UnifiedResponseEnvelopeDTO:
	# 1. 从协议载荷构建权威创角请求 DTO
	var payload_map: Dictionary = request.payload if request.payload is Dictionary else {}
	var creation_request := AuthoritativeCharacterCreationRequestDTO.new()
	creation_request.account_id = request.account_id
	creation_request.slot_id = _resolve_creation_slot_index(payload_map, gateway)
	var raw_world_id := str(payload_map.get("world_id", "")).strip_edges()
	if raw_world_id.is_empty() and gateway != null and gateway.context != null:
		raw_world_id = str(gateway.context.selected_world_id).strip_edges()
	creation_request.world_id = raw_world_id
	creation_request.character_name = str(payload_map.get("character_name", ""))
	creation_request.request_seed = int(payload_map.get("request_seed", 0))
	if payload_map.get("extra_custom_fields") is Dictionary:
		creation_request.extra_custom_fields = (payload_map.get("extra_custom_fields") as Dictionary).duplicate(true)
	for option_key in ["selected_origin_id", "selected_positive_trait", "selected_negative_trait", "reroll_nonce", "gender", "starter_kit_id"]:
		if payload_map.has(option_key) and not creation_request.extra_custom_fields.has(option_key):
			creation_request.extra_custom_fields[option_key] = payload_map[option_key]

	# 2. 按创角协议动作分发快照读取、命途预览或权威创角提交
	match request.action_type:
		"GET_CREATION_UI_SNAPSHOT":
			var ui_snapshot: Dictionary = {}
			if gateway != null and gateway.has_method("get_creation_ui_snapshot"):
				ui_snapshot = gateway.get_creation_ui_snapshot()
			if ui_snapshot.is_empty() and gateway != null:
				var manifest: Dictionary = gateway.get_adapted_mod_manifest()
				ui_snapshot = CreationUiSnapshotBuilder.build_creation_ui_snapshot(manifest, [], [])
			elif ui_snapshot.is_empty():
				ui_snapshot = CreationUiSnapshotBuilder.build_creation_ui_snapshot({}, [], [])
			return UnifiedProtocolFactory.create_ok_with_key(
				request.request_id, {"creation_ui_snapshot": ui_snapshot}, "protocol.character_creation.ui_snapshot_ok"
			)

		"ROLL_CHARACTER_PREVIEW":
			var manifest: Dictionary = gateway.get_adapted_mod_manifest() if gateway != null else {}
			var roll_result := AuthoritativeReincarnationSolver.resolve_reincarnation_package(creation_request, creation_request.request_seed, manifest)
			if bool(roll_result.get("success", false)):
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, roll_result, "protocol.character_creation.roll_ok"
				)
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				String(roll_result.get("error_code", BackendErrorCodes.ERR_ROLL_FAILED)),
				{}, roll_result, String(roll_result.get("message", ""))
			)

		"CREATE_AUTHORITATIVE_CHARACTER":
			var world_repository := WorldArchiveRepository.get_instance()
			if world_repository != null and not creation_request.world_id.is_empty() and not world_repository.has_world(creation_request.world_id):
				world_repository.create_world(creation_request.world_id, creation_request.world_id, creation_request.request_seed)
			var creation_flow_result := WorldCharacterCreationOrchestrator.execute_creation_and_boot_prologue(
				creation_request, gateway, gateway.get_adapted_mod_manifest() if gateway != null else {}
			)
			if not bool(creation_flow_result.get("success", false)):
				return UnifiedProtocolFactory.create_error_from_code(
					request.request_id,
					String(creation_flow_result.get("error_code", BackendErrorCodes.ERR_CHARACTER_CREATE_FAILED)),
					{}, creation_flow_result, String(creation_flow_result.get("message", ""))
				)
			# 3. 绑定序章运行态会话并返回创建与序章首步快照
			var prologue_context: CharacterPrologueContext = creation_flow_result.get("prologue_context", null)
			var profile: Variant = creation_flow_result.get("profile", null)
			var bound_slot_name := "SLOT_" + str(creation_request.slot_id).pad_zeros(2)
			var dag_session: Variant = creation_flow_result.get("dag_session", prologue_context.active_dag_session if prologue_context != null else null)
			var effective_manifest: Dictionary = creation_flow_result.get("adapted_mod_manifest", gateway.get_adapted_mod_manifest() if gateway != null else {})
			WorldSessionRuntimeService.bind_prologue_session(prologue_context, profile, dag_session, effective_manifest)
			if gateway != null and gateway.context != null:
				gateway.context.selected_slot_id = bound_slot_name
			var presentation: Variant = creation_flow_result.get("presentation", null)
			var response_payload := {
				"character_id": String(creation_flow_result.get("character_id", "")),
				"character_name": String(creation_flow_result.get("character_name", "")),
				"slot_id": bound_slot_name,
				"world_id": String(creation_flow_result.get("world_id", "")),
				"prologue_started": prologue_context != null,
				"prologue_state": _build_prologue_state_payload(prologue_context),
				"presentation": presentation.to_dto() if (presentation != null and presentation.has_method("to_dto")) else {}
			}
			return UnifiedProtocolFactory.create_ok_with_key(
				request.request_id, response_payload, "protocol.character_creation.create_ok"
			)

	return UnifiedProtocolFactory.create_unhandled_action_response(request.request_id, request.action_type)

## 构造当前活跃序章状态的协议响应载荷
static func _build_prologue_state_payload(prologue_context: CharacterPrologueContext) -> Dictionary:
	return PrologueDagStepHelper.build_active_state_payload(
		prologue_context,
		PrologueExecutionKernel.create_dag_session,
		PrologueExecutionKernel.render_dag_node_packet
	)

## 分发角色序章阶段客户端协议动作（启动、状态查询、推进、完结/跳过与世界探索交接）
static func dispatch_prologue(request: ClientRequestEnvelopeDTO, gateway: Variant) -> UnifiedResponseEnvelopeDTO:
	# 1. 提取当前会话的序章上下文与角色档案
	var payload_map: Dictionary = request.payload if request.payload is Dictionary else {}
	var prologue_context := WorldSessionRuntimeService.get_prologue_context() as CharacterPrologueContext
	var profile := WorldSessionRuntimeService.get_character_profile() as CharacterProfile

	# 2. 按序章协议动作分发启动、查询、步进与完结移交
	match request.action_type:
		"START_PROLOGUE":
			if prologue_context == null:
				return UnifiedProtocolFactory.create_error_from_code(
					request.request_id, BackendErrorCodes.ERR_NO_PROLOGUE_CONTEXT
				)
			var start_payload := _build_prologue_state_payload(prologue_context)
			if start_payload.is_empty():
				return UnifiedProtocolFactory.create_error_from_code(
					request.request_id, BackendErrorCodes.MOD_ERR_MISSING_PROLOGUE_DAG
				)
			return UnifiedProtocolFactory.create_ok_with_key(
				request.request_id, start_payload, "protocol.character_creation.prologue_boot_ok"
			)

		"GET_PROLOGUE_STATE":
			if prologue_context == null:
				return UnifiedProtocolFactory.create_error_from_code(
					request.request_id, BackendErrorCodes.ERR_NO_PROLOGUE_CONTEXT
				)
			return UnifiedProtocolFactory.create_ok_with_key(
				request.request_id, _build_prologue_state_payload(prologue_context), "protocol.character_creation.prologue_boot_ok"
			)

		"ADVANCE_PROLOGUE":
			if prologue_context == null:
				return UnifiedProtocolFactory.create_error_from_code(
					request.request_id, BackendErrorCodes.ERR_NO_PROLOGUE_CONTEXT
				)
			var choice_identifier := str(payload_map.get("choice_id", "NEXT")).strip_edges()
			var step_result := PrologueExecutionKernel.advance_prologue_step(prologue_context, choice_identifier, payload_map, profile)
			var is_step_succeeded := bool(step_result.get("success", false))
			var step_packet: Variant = step_result.get("packet", null)
			var current_state := _build_prologue_state_payload(prologue_context)
			var step_payload := {
				"dag_id": str(current_state.get("dag_id", prologue_context.current_dag_id)),
				"node_id": str(current_state.get("node_id", prologue_context.current_node_id)),
				"node_type": int(current_state.get("node_type", 1)),
				"current_stage": prologue_context.current_stage,
				"step_index": prologue_context.step_index,
				"is_completed": prologue_context.is_completed,
				"narrative_text": str(current_state.get("narrative_text", "")),
				"choices": current_state.get("choices", []),
				"available_actions": current_state.get("available_actions", []),
				"cutscene_trigger": str(current_state.get("cutscene_trigger", "")),
				"packet": step_packet.to_dto() if (step_packet != null and step_packet.has_method("to_dto")) else {}
			}
			if is_step_succeeded:
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, step_payload, "protocol.character_creation.prologue_advance_ok"
				)
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				String(step_result.get("error_code", BackendErrorCodes.ERR_PROLOGUE_ADVANCE_FAILED)),
				{}, step_payload, String(step_result.get("message", ""))
			)

		"COMPLETE_PROLOGUE", "SKIP_PROLOGUE":
			if prologue_context == null:
				return UnifiedProtocolFactory.create_error_from_code(
					request.request_id, BackendErrorCodes.ERR_NO_PROLOGUE_CONTEXT
				)
			var cutscene_id := str(payload_map.get("cutscene_id", ""))
			if not cutscene_id.is_empty():
				PrologueCutscenePort.dispatch_cutscene(cutscene_id, request.action_type == "SKIP_PROLOGUE")
			var completion_result := PrologueExecutionKernel.complete_prologue_to_handoff(
				prologue_context,
				profile,
				{
					"extra_attributes": payload_map.get("extra_attributes", {}) if payload_map.get("extra_attributes") is Dictionary else {},
					"initial_gold": int(payload_map.get("initial_gold", -1)),
					"active_mods": gateway.active_mods if gateway != null else [],
				}
			)
			if not bool(completion_result.get("success", false)):
				return UnifiedProtocolFactory.create_error_from_code(
					request.request_id,
					String(completion_result.get("error_code", BackendErrorCodes.ERR_PROLOGUE_COMPLETE_FAILED)),
					{}, completion_result, String(completion_result.get("message", ""))
				)
			# 3. 结算序章并经网关或运行态服务移交世界探索
			var handoff: PrologueHandoffDTO = completion_result.get("handoff", null)
			var handoff_result: Dictionary = {}
			if gateway != null:
				handoff_result = gateway.handoff_prologue_to_world_exploration(handoff)
			else:
				var world_snapshot := WorldSessionRuntimeService.activate_world_session({
					"account_id": handoff.account_id,
					"character_id": handoff.character_id,
					"character_name": handoff.character_name,
					"race_id": handoff.race_id,
					"current_location_id": handoff.assigned_start_location_id,
					"wallet_gold": handoff.initial_gold,
					"attribute_values": handoff.allocated_attributes,
					"attribute_levels": handoff.allocated_attributes,
					"character_profile": profile,
					"prologue_context": prologue_context
				}, true)
				handoff_result = {"success": true, "snapshot": world_snapshot}
			var is_handoff_succeeded := bool(handoff_result.get("success", false))
			var snapshot_object: Variant = handoff_result.get("snapshot", null)
			var snapshot_map: Dictionary = snapshot_object.to_dto() if (snapshot_object != null and snapshot_object.has_method("to_dto")) else {}
			var handoff_payload := {
				"completed": is_handoff_succeeded,
				"handoff": handoff.to_dto() if handoff != null else {},
				"initial_hud_snapshot": snapshot_map
			}
			if is_handoff_succeeded:
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, handoff_payload, "protocol.character_creation.prologue_handoff_ok"
				)
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				String(handoff_result.get("error_code", BackendErrorCodes.ERR_PROLOGUE_HANDOFF_FAILED)),
				{}, handoff_payload, String(handoff_result.get("message", ""))
			)

	return UnifiedProtocolFactory.create_unhandled_action_response(request.request_id, request.action_type)
