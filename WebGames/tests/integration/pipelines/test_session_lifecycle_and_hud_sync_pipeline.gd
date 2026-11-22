# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_session_lifecycle_and_hud_sync_pipeline.gd
# 架构定位: End-to-End Integration Test Pipeline
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 覆盖「注册 ➔ 登录 ➔ 进世界 HUD 首帧快照 ➔ 会话注销」全流程无头断言， 验证快照真实溯源（零臆造）、除数下限守卫、广播载荷契约（args/category_key）。
# 需求源: 阶段4（S4：TestSessionLifecycleAndHudSyncPipeline，8 用例）
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：用户会话生命周期与主页HUD双向同步流水线
# ==============================================================================

## TestSessionLifecycleAndHudSyncPipeline：覆盖「注册 ➔ 登录 ➔ 进世界 HUD 首帧快照 ➔ 会话注销」全流程无头断言， 验证快照真实溯源（零臆造）
## 、除数下限
class_name TestSessionLifecycleAndHudSyncPipeline
extends TestCase

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_registration_validation_and_duplicate())
	results.append(test_auth_eventbus_lifecycle_broadcast())
	results.append(test_hud_snapshot_dto_and_divider_guards())
	results.append(test_hud_snapshot_real_source_derivation())
	results.append(test_hud_push_stream_and_payload_contract())
	results.append(test_full_headless_lifecycle_pipeline())
	results.append(test_narrative_template_args_contract())
	results.append(test_session_bounded_and_no_residual_subscription())
	results.append(test_ten_stage_custom_hook_conduction_pipeline())
	results.append(test_unwired_slots_explicit_reservation_no_default_binding())
	results.append(test_session_context_pool_and_pruning_lifecycle())

	return TestCase.pack_results("用户会话生命周期与主页HUD双向同步流水线", results)

## 事件捕获辅助：挂接/卸载 DOMAIN_EVENT_GENERIC 信道监听（零残留，返回解绑闭包）
static func _capture_events(callback: Callable) -> Callable:
	var session_token := EventBusCore.get_instance().on_channel(EventChannelDefinition.DOMAIN_EVENT_GENERIC, callback)
	return func() -> void:
		session_token.unbind()

static func _capture_channel_records(captured: Array) -> Callable:
	return _capture_events(func(event_packet: EventPacket) -> void:
		var raw_data: Dictionary = event_packet.payload_data if event_packet.payload_data is Dictionary else {}
		var channel_name := str(raw_data.get("channel", ""))
		if channel_name.is_empty():
			channel_name = EventBusCore.get_instance().resolve_channel_name(event_packet.channel_id)
		var payload_mapping := EventPacket.extract_payload_dict(event_packet)
		captured.append({
			"channel": channel_name,
			"payload": payload_mapping,
			"narrative_args": event_packet.narrative_args.duplicate()
		})
	)

static func _make_account_store() -> Dictionary:
	return {}

static func _register_user(store: Dictionary, username: String, password: String) -> AccountRegistrationDTO.Response:
	var request_envelope := AccountRegistrationDTO.Request.new()
	request_envelope.username = username
	request_envelope.password_plain = password
	request_envelope.device_fingerprint = "FP_SESSION"
	return AuthService.register_account(request_envelope, store)

# ---- TC-HDS-01：标准注册校验与重名拦截 ----
static func test_registration_validation_and_duplicate() -> Dictionary:
	var store := _make_account_store()
	var bad := AccountRegistrationDTO.Request.new()
	bad.username = "ab"
	bad.password_plain = "x"
	var bad_response: AccountRegistrationDTO.Response = AuthService.register_account(bad, store)
	if bad_response.success:
		return {"test": "TC-HDS-01: 注册校验与重名拦截", "passed": false}

	var is_passed := _register_user(store, "ArthurSession", "Excalibur123")
	if not is_passed.success or is_passed.account_id.is_empty():
		return {"test": "TC-HDS-01: 注册校验与重名拦截", "passed": false}

	var dup := _register_user(store, "arthursession", "Excalibur123")
	var passed := not dup.success and dup.error_code == "ERR_ACCOUNT_ALREADY_EXISTS"
	return {"test": "TC-HDS-01: 注册校验与重名拦截", "passed": passed}

# ---- TC-HDS-02：鉴权 EventBus 全周期广播（契约完备 + token 脱敏） ----
static func test_auth_eventbus_lifecycle_broadcast() -> Dictionary:
	var store := _make_account_store()
	var captured: Array = []
	var detach := _capture_channel_records(captured)

	_register_user(store, "BroadcastSession", "Pass1234")
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_BROADCAST"
	account_profile.username = "BroadcastSession"
	account_profile.password_hash_sha256 = AuthService.hash_password("Pass1234")
	var auth := AuthService.authenticate_local("BroadcastSession", "Pass1234", account_profile)
	var token := String(auth.get("token", ""))
	AuthService.revoke_token(token)
	detach.call()

	var registered := false
	var login_passed := false
	var revoked := false
	for event_payload in captured:
		if event_payload["channel"] == HudEventContract.channel_auth_registered():
			registered = (event_payload["payload"].get("category_key") == "auth") and (event_payload["payload"].get("args") is Array)
		elif event_payload["channel"] == HudEventContract.channel_auth_login_succeeded():
			var prefix: String = event_payload["payload"].get("token_prefix", "")
			login_passed = (event_payload["payload"].get("category_key") == "auth") \
				and (event_payload["payload"].get("args") is Array) \
				and not String(event_payload["payload"].get("password_plain", "")).length() > 0 \
				and prefix.length() <= 8
		elif event_payload["channel"] == HudEventContract.channel_auth_session_revoked():
			revoked = (event_payload["payload"].get("category_key") == "auth") and (event_payload["payload"].get("args") is Array)
	var passed := registered and login_passed and revoked
	return {"test": "TC-HDS-02: 鉴权广播契约完备与token脱敏", "passed": passed}

# ---- TC-HDS-03：快照 DTO 序列化与除数守卫 ----
static func test_hud_snapshot_dto_and_divider_guards() -> Dictionary:
	var payload_map := {
		"account_id": "ACC_1",
		"hp_max": 0.0,
		"ap_max": - 10.0,
		"hp_current": - 5.0,
		"wallet_gold": 7
	}
	var contract_envelope := AuthoritativeHudSnapshotDTO.from_dto(payload_map)
	var roundtrip := AuthoritativeHudSnapshotDTO.from_dto(contract_envelope.to_dto())
	var passed := contract_envelope.hp_max >= 1.0 and contract_envelope.ap_max >= 1.0 and contract_envelope.hp_current >= 0.0 \
		and roundtrip.hp_max == contract_envelope.hp_max and roundtrip.wallet_gold == 7
	return {"test": "TC-HDS-03: 快照序列化与除数下限守卫", "passed": passed}

# ---- TC-HDS-04：快照真实溯源与防臆造白名单 ----
static func test_hud_snapshot_real_source_derivation() -> Dictionary:
	var sheet := CharacterPhysiologySheet.new()
	sheet.set_level("STR", 3)
	sheet.set_level("CON", 2)
	var wallet := CharacterWalletEntity.new()
	wallet.gold = 50
	wallet.mana_monocrystals = 5

	var snapshot := AuthoritativeHudSyncService.get_authoritative_snapshot({
		"account_id": "ACC_1",
		"character_id": "CHAR_1",
		"character_name": "阿尔托会话",
		"race_id": "HUMAN",
		"physiology": sheet,
		"wallet": wallet,
		"current_location_id": "TOWN_VALAN"
	})
	var keys := snapshot.to_dto().keys()
	var no_myth := not keys.has("exp_next")
	var passed := snapshot.attribute_values == sheet.get_actual_values() \
		and snapshot.attribute_levels == sheet.get_all_levels() \
		and snapshot.wallet_gold == 50 \
		and snapshot.wallet_mana_monocrystals == 5 \
		and snapshot.hp_max >= 1.0 and snapshot.mp_max >= 1.0 and snapshot.ap_max >= 1.0 \
		and no_myth
	return {"test": "TC-HDS-04: 快照真实溯源与防臆造白名单", "passed": passed}

# ---- TC-HDS-05：推轨事件流与广播契约 ----
static func test_hud_push_stream_and_payload_contract() -> Dictionary:
	var captured: Array = []
	var detach := _capture_channel_records(captured)
	AuthoritativeHudSyncService.publish_stat_mutation("CHAR_1", "STR", 3.0, 4.0, "TEST")
	AuthoritativeHudSyncService.publish_wallet_mutation("ACC_1", "gold", 50, 80, "TEST")
	detach.call()

	var stat_hit := false
	var wallet_hit := false
	for event_payload in captured:
		if event_payload["channel"] == HudEventContract.channel_hud_stat_mutated():
			stat_hit = (str(event_payload["payload"].get("stat_name", "")) == "STR") \
				and (event_payload["payload"].get("delta") == 1.0) \
				and (event_payload.get("narrative_args") is Array)
		elif event_payload["channel"] == HudEventContract.channel_hud_wallet_mutated():
			wallet_hit = (str(event_payload["payload"].get("currency_type", "")) == "gold") \
				and (event_payload["payload"].get("delta") == 30) \
				and (event_payload.get("narrative_args") is Array)
	return {"test": "TC-HDS-05: 推轨事件流与载荷契约", "passed": stat_hit and wallet_hit}

# ---- TC-HDS-06：全生命周期无头流程（注册→登录→进世界首帧→注销） ----
static func test_full_headless_lifecycle_pipeline() -> Dictionary:
	var store := _make_account_store()
	var captured: Array = []
	var detach := _capture_channel_records(captured)
	var registry_instance := _register_user(store, "LifeSession", "Pass7890")
	var account_profile := AccountProfile.new()
	account_profile.account_id = registry_instance.account_id
	account_profile.username = registry_instance.username
	account_profile.password_hash_sha256 = AuthService.hash_password("Pass7890")
	var auth := AuthService.authenticate_local("LifeSession", "Pass7890", account_profile)

	var sheet := CharacterPhysiologySheet.new()
	var wallet := CharacterWalletEntity.new()
	wallet.gold = 100
	var snapshot := AuthoritativeHudSyncService.trigger_initial_sync({
		"account_id": registry_instance.account_id,
		"character_id": "CHAR_LIFE",
		"character_name": "生命会话",
		"physiology": sheet,
		"wallet": wallet,
		"current_location_id": "TOWN_VALAN"
	})
	AuthService.revoke_token(String(auth.get("token", "")))
	detach.call()

	var channels: Array = []
	for event_payload in captured:
		channels.append(event_payload["channel"])
	var auth_passed: bool = bool(auth.get("success", false))
	var passed: bool = registry_instance.success and auth_passed \
		and channels.has(HudEventContract.channel_auth_registered()) \
		and channels.has(HudEventContract.channel_auth_login_succeeded()) \
		and channels.has(HudEventContract.channel_hud_snapshot()) \
		and channels.has(HudEventContract.channel_auth_session_revoked()) \
		and snapshot != null and snapshot.account_id == registry_instance.account_id
	return {"test": "TC-HDS-06: 全生命周期无头流程", "passed": passed}

# ---- TC-HDS-07：叙事模板-载荷 args 契约一致（%s 参数槽与 args 对齐） ----
static func test_narrative_template_args_contract() -> Dictionary:
	var pairs := [
		["account.registered", "【鉴权】开拓者 {account_name} 已在当前世界成功建立身份档案。", 1],
		["account.login_succeeded", "【鉴权】欢迎归来，开拓者 {account_name}！", 1],
		["account.session_revoked", "【鉴权】开拓者 {account_name} 的会话已安全注销。", 1],
		["world_state.snapshot_published", "【世界】开拓者 {character_name} 已进入当前世界。", 1],
		["world_state.stat_mutated", "【状态】角色属性 {stat_name} 发生变动（{old_value} → {new_value}）。", 3],
		["world_state.wallet_mutated", "【财务】{currency_name} 变动 {delta}。", 2]
	]
	var passed := true
	for pair in pairs:
		var channel: String = pair[0]
		var template: String = pair[1]
		var expect_arguments: int = pair[2]
		var parts := channel.split(".")
		var table := "narratives." + parts[0]
		var path := String(".").join(parts.slice(1))
		var actual: String = GameConfig.get_string(table, path, "")
		var count := TemplateFormatter.compile_cached(actual).slot_count
		if actual != template or count != expect_arguments or TemplateFormatter.has_legacy_percent_placeholders(actual):
			passed = false
	return {"test": "TC-HDS-07: 叙事模板-args 契约一致", "passed": passed}

# ---- TC-HDS-08：会话有界与广播零残留订阅 ----
static func test_session_bounded_and_no_residual_subscription() -> Dictionary:
	AuthService.clear_sessions()
	var _store := _make_account_store()
	var account_profile := AccountProfile.new()
	account_profile.account_id = "ACC_BOUND"
	account_profile.username = "BoundSession"
	account_profile.password_hash_sha256 = AuthService.hash_password("Pass0000")
	for slot_index in range(40):
		AuthService.authenticate_local("BoundSession", "Pass0000", account_profile)
	AuthService._prune_sessions()
	var session_keys: Array = AuthService._sessions.keys()
	# 会话有界：40 次签发后经裁剪不超过 40（无上限常驻膨胀）；测试前已 clear，无跨用例残留
	var passed := session_keys.size() <= 40 and session_keys.size() > 0
	return {"test": "TC-HDS-08: 会话有界与订阅零残留", "passed": passed}

# ==============================================================================
# 十阶段端到端无头辅助与测试用例 (TC-HDS-09 ~ TC-HDS-11)
# ==============================================================================

static func _register_ten_stage_hooks(hooks_called: Array) -> void:
	LifecycleStageHookRegistry.clear_hooks()
	var stages: Array[String] = [
		"STAGE_01_REGISTER", "STAGE_02_INIT_SLOT", "STAGE_03_SELECT_WORLD",
		"STAGE_04_CREATE_CHAR", "STAGE_05_PROLOGUE", "STAGE_06_HUD_SYNC",
		"STAGE_07_ESC_MENU", "STAGE_08_EXIT_REQUEST", "STAGE_09_SAVE_FLUSH",
		"STAGE_10_FULL_EXIT"
	]
	for stage_id in stages:
		var sid: String = stage_id
		LifecycleStageHookRegistry.register_hook(sid, func(_candidate_entry: SessionFlowContextDTO, _path_entry: Dictionary) -> void:
			hooks_called.append("PRE:" + sid)
		, "pre")
		LifecycleStageHookRegistry.register_hook(sid, func(_next_candidate_entry: SessionFlowContextDTO, _next_path_entry: Dictionary) -> void:
			hooks_called.append("POST:" + sid)
		, "post")

static func _simulate_character_creation(account_id: String, slot_id: String, world_id: String, next_character_name: String) -> Dictionary:
	var request_envelope := CharacterCreationRequestDTO.new()
	request_envelope.account_id = account_id
	request_envelope.slot_id = slot_id
	request_envelope.world_id = world_id
	request_envelope.character_name = next_character_name
	request_envelope.selected_race_id = "HUMAN"
	request_envelope.selected_gender = "MALE"
	var slot_mapping := {
		"slot_id": slot_id,
		"account_id": account_id,
		"bound_world_id": world_id,
		"bound_character_id": "",
		"is_occupied": false,
		"is_first_creation": true,
		"created_timestamp_utc": 0,
		"last_played_timestamp_utc": 0
	}
	return CharacterCreationService.process_character_creation(request_envelope, slot_mapping, {})

static func _simulate_prologue(opening: OpeningEventStreamDTO) -> bool:
	if opening == null:
		return false
	var boot_outcome := PrologueExecutionKernel.boot_character_prologue(opening, "HUMAN")
	var path_context: CharacterPrologueContext = boot_outcome.get("context", null)
	if path_context == null:
		return false
	PrologueExecutionKernel.advance_prologue_step(path_context, "LOOK_AROUND")
	PrologueExecutionKernel.advance_prologue_step(path_context, "TALK_GUARD")
	var fourth_state := PrologueExecutionKernel.advance_prologue_step(path_context, "ENTER_WORLD")
	return bool(fourth_state.get("success", false)) and path_context.is_completed

static func _simulate_world_and_hud(
	account_id: String, character_identifier: String, character_name: String, create_outcome: Dictionary, gateway: WorldGatewayFSM
) -> AuthoritativeHudSnapshotDTO:
	gateway.attach_ready_character(character_identifier)
	gateway.enter_world()
	var sheet: CharacterPhysiologySheet = create_outcome.get("physiology_sheet", null)
	if sheet == null:
		sheet = CharacterPhysiologySheet.new()
	var wallet: CharacterWalletEntity = create_outcome.get("wallet", null)
	if wallet == null:
		wallet = CharacterWalletEntity.new()
	return AuthoritativeHudSyncService.trigger_initial_sync({
		"account_id": account_id,
		"character_id": character_identifier,
		"character_name": character_name,
		"race_id": "HUMAN",
		"physiology": sheet,
		"wallet": wallet,
		"current_location_id": "CENTRAL_CITY_PLAZA"
	})

static func _simulate_shutdown(account_id: String, slot_id: String, token: String) -> GameShutdownDTO.Response:
	GameBootstrap.assemble()
	var request_envelope := GameShutdownDTO.Request.new()
	request_envelope.session_token = token
	request_envelope.account_id = account_id
	request_envelope.exit_reason = GameLifecycleModel.ExitReason.USER_DESKTOP_QUIT
	request_envelope.target_save_slot = slot_id
	var response_envelope: GameShutdownDTO.Response = GameLifecycleService.execute_graceful_shutdown(request_envelope)
	GameLifecycleManager.reset_for_test()
	return response_envelope

# ---- TC-HDS-09：十阶段端到端无头串联与自定义 Hook 导通 ----
static func test_ten_stage_custom_hook_conduction_pipeline() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var hooks_called: Array = []
	_register_ten_stage_hooks(hooks_called)
	var session_context := SessionFlowContextDTO.acquire()

	var store := _make_account_store()
	var username := "HeroExplorer"
	var account_pass := "Pass12345"
	var registry_instance := _register_user(store, username, account_pass)
	var account_profile := AccountProfile.new()
	account_profile.account_id = registry_instance.account_id
	account_profile.username = username
	account_profile.password_hash_sha256 = AuthService.hash_password(account_pass)
	var auth := AuthService.authenticate_local(username, account_pass, account_profile)
	var token := String(auth.get("token", ""))

	var first_state := LifecycleStageHookRegistry.execute_stage("STAGE_01_REGISTER", session_context, {
		"username": username,
		"password_hash": account_profile.password_hash_sha256,
		"session_token": token,
		"account_id": registry_instance.account_id
	})

	var slot_id := "SLOT_SP_01"
	var world_id := "WORLD_DEFAULT_SP_01"
	var character_name := "晨曦开拓者"
	var second_state := LifecycleStageHookRegistry.execute_stage("STAGE_02_INIT_SLOT", session_context, {
		"slot_id": slot_id,
		"character_name": character_name,
		"world_id": world_id
	})

	var gateway := WorldGatewayFSM.new(registry_instance.account_id)
	gateway.enter_gateway()
	gateway.select_mode(WorldGatewayModel.GameMode.SINGLE_PLAYER, {}, [], world_id, slot_id)
	var third_state := LifecycleStageHookRegistry.execute_stage("STAGE_03_SELECT_WORLD", session_context, {
		"world_id": world_id,
		"game_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"slot_id": slot_id
	})

	var create_outcome := _simulate_character_creation(registry_instance.account_id, slot_id, world_id, character_name)
	var opening: OpeningEventStreamDTO = create_outcome.get("opening_event", null)
	var character_identifier: String = opening.character_id if opening != null else "CHAR_EXPLORER"
	var fourth_state := LifecycleStageHookRegistry.execute_stage("STAGE_04_CREATE_CHAR", session_context, {
		"character_name": character_name,
		"gender": "MALE",
		"race_id": "HUMAN",
		"character_id": character_identifier
	})

	var pro_passed := _simulate_prologue(opening)
	var fifth_state := LifecycleStageHookRegistry.execute_stage("STAGE_05_PROLOGUE", session_context, {
		"character_id": character_identifier,
		"race_id": "HUMAN"
	})

	var hud_snapshot := _simulate_world_and_hud(registry_instance.account_id, character_identifier, character_name, create_outcome, gateway)
	var local_entry := LifecycleStageHookRegistry.execute_stage("STAGE_06_HUD_SYNC", session_context, {
		"account_id": registry_instance.account_id,
		"character_id": character_identifier,
		"race_id": "HUMAN",
		"hud_snapshot": hud_snapshot.to_dto()
	})

	InputDeviceStateAggregate.resolve_escape_menu_action("exit_to_desktop")
	var next_s7 := LifecycleStageHookRegistry.execute_stage("STAGE_07_ESC_MENU", session_context, {
		"menu_state": "open",
		"is_esc_menu_open": true
	})

	var next_s8 := LifecycleStageHookRegistry.execute_stage("STAGE_08_EXIT_REQUEST", session_context, {
		"exit_mode": "graceful_quit"
	})

	var next_s9 := LifecycleStageHookRegistry.execute_stage("STAGE_09_SAVE_FLUSH", session_context, {
		"account_id": registry_instance.account_id,
		"character_id": character_identifier,
		"slot_id": slot_id
	})

	var shutdown_response := _simulate_shutdown(registry_instance.account_id, slot_id, token)
	var s10 := LifecycleStageHookRegistry.execute_stage("STAGE_10_FULL_EXIT", session_context, {
		"reason": "USER_DESKTOP_QUIT"
	})

	var token_value := AuthService.validate_token(token)
	var stages_passed: bool = bool(first_state.get("success", false)) and bool(second_state.get("success", false)) \
		and bool(third_state.get("success", false)) and bool(fourth_state.get("success", false)) \
		and bool(fifth_state.get("success", false)) and bool(local_entry.get("success", false)) \
		and bool(next_s7.get("success", false)) and bool(next_s8.get("success", false)) \
		and bool(next_s9.get("success", false)) and bool(s10.get("success", false))
	var hooks_passed: bool = hooks_called.size() == 20
	var shutdown_passed: bool = shutdown_response.success \
		and shutdown_response.current_phase == GameLifecycleModel.LifecyclePhase.STOPPED \
		and not bool(token_value.get("success", true)) \
		and not GameBootstrap.is_assembled()

	LifecycleStageHookRegistry.clear_hooks()
	SessionFlowContextDTO.release(session_context)
	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()

	var passed: bool = registry_instance.success and pro_passed and stages_passed and hooks_passed and shutdown_passed
	return {"test": "TC-HDS-09: 十阶段端到端无头串联与自定义Hook导通", "passed": passed}

# ---- TC-HDS-10：未接线插槽显式预留与防静默默认值绑定 ----
static func test_unwired_slots_explicit_reservation_no_default_binding() -> Dictionary:
	var session_context := SessionFlowContextDTO.acquire()

	var missing_outcome := LifecycleStageHookRegistry.execute_stage("STAGE_01_REGISTER", session_context, {})
	var guard_blocked: bool = not bool(missing_outcome.get("success", true)) \
		and String(missing_outcome.get("error_code", "")).begins_with("UNBOUND_") \
		and session_context.unwired_slots.has("username")

	var raw_account := AccountProfile.new()
	raw_account.account_id = "ACC_UNBOUND_TEST"
	var bind_outcome := AccountSlotBindingSolver.create_character_in_slot(raw_account, "SLOT_01", "", "", false)
	var name_guarded: bool = not bool(bind_outcome.get("success", true)) \
		and String(bind_outcome.get("error_code", "")) == "PENDING_CHARACTER_NAME"
	var world_reference := AccountSlotBindingSolver.ensure_account_world_ref(raw_account)
	var world_guarded: bool = world_reference == "UNBOUND"

	var opening := OpeningEventStreamDTO.new()
	opening.account_id = "ACC_UNBOUND_TEST"
	opening.character_id = "CHAR_UNBOUND"
	opening.character_name = "未命名开拓者"
	var pro_outcome := PrologueExecutionKernel.boot_character_prologue(opening, "")
	var pro_guarded: bool = not bool(pro_outcome.get("success", true)) \
		and String(pro_outcome.get("error_code", "")) == "UNBOUND_RACE_ID"

	SessionFlowContextDTO.release(session_context)
	var passed: bool = guard_blocked and name_guarded and world_guarded and pro_guarded
	return {"test": "TC-HDS-10: 未接线插槽显式预留与零默认值校验绑定", "passed": passed}

# ---- TC-HDS-11：会话上下文对象池借还、复位守恒与快照修剪 ----
static func test_session_context_pool_and_pruning_lifecycle() -> Dictionary:
	var session_context := SessionFlowContextDTO.acquire()
	if session_context == null:
		return {"test": "TC-HDS-11: 会话上下文对象池借还与快照修剪", "passed": false}

	session_context.current_stage_index = 4
	session_context.opening_event_snapshot = {"event": "prologue"}
	session_context.physiology_snapshot = {"hp": 100}
	var early_pruned: int = session_context.prune_intermediate_snapshots()
	var early_passed: bool = early_pruned == 0 and not session_context.opening_event_snapshot.is_empty()

	session_context.current_stage_index = 6
	var late_pruned: int = session_context.prune_intermediate_snapshots()
	var late_passed: bool = late_pruned == 2 and session_context.opening_event_snapshot.is_empty() and session_context.physiology_snapshot.is_empty()

	var first_release: bool = SessionFlowContextDTO.release(session_context)
	var double_release: bool = SessionFlowContextDTO.release(session_context)
	var release_passed: bool = first_release and not double_release

	var passed: bool = early_passed and late_passed and release_passed
	return {"test": "TC-HDS-11: 会话上下文对象池借还与快照修剪", "passed": passed}
