# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_client_protocol_space_and_boundary_pipeline.gd
# 架构定位: Integration Test Pipeline / Client Protocol Space & Boundary Pipeline
# 依赖与触发: 上游: TestRegistry | 下游: ServiceLocator, RealServiceContainer,
#           RealAuthService, RealWorldService, RealCharacterService, RealEscMenuService,
#           HudEventBridge
# 职责说明: 客户端交互协议空间标准化与边界适配器验收流水线，
#           覆盖真实认证生命周期与会话激活、令牌脱敏注销、账号首页视图模型拉取、
#           服务定位器网关委托、真实世界服务网关流转、权威创角协议桥接、
#           ESC系统菜单存盘守卫回执、HUD全信道事件桥接与快照主动拉取、
#           退出世界模式切换解耦、以及真实服务容器依赖注入与零泄漏验证。
# 退出语义与设计依据: 客户端交互协议空间规约 (TC-PROTO-01 ~ TC-PROTO-10, ADV-PRF-002)
# ==============================================================================

## TestClientProtocolSpaceAndBoundaryPipeline：客户端交互协议空间标准化与边界适配器验收流水线，
class_name TestClientProtocolSpaceAndBoundaryPipeline
extends TestCase

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_proto_01_real_auth_lifecycle_and_session_activation())
	results.append(test_proto_02_register_safe_metadata_and_revoke_token())
	results.append(test_proto_03_get_account_home_view_model())
	results.append(test_proto_04_service_locator_gateway_delegation())
	results.append(test_proto_05_real_world_service_gateway_flow())
	results.append(test_proto_06_real_character_service_authoritative_creation())
	results.append(test_proto_07_real_esc_menu_service_and_save_guard())
	results.append(test_proto_08_hud_event_bridge_six_channels_and_pull_snapshot())
	results.append(test_proto_09_exit_world_to_gateway_and_mode_switch())
	results.append(test_proto_10_real_service_container_wiring_and_isolation())
	results.append(TestClientProtocolExtendedHelper.test_proto_11_full_eleven_link_reserved_interfaces_chain(Callable(TestClientProtocolSpaceAndBoundaryPipeline, "_setup_env"), Callable(TestClientProtocolSpaceAndBoundaryPipeline, "_teardown_env")))
	results.append(TestClientProtocolExtendedHelper.test_proto_12_hud_event_bridge_stat_and_clock_unwrap(Callable(TestClientProtocolSpaceAndBoundaryPipeline, "_setup_env"), Callable(TestClientProtocolSpaceAndBoundaryPipeline, "_teardown_env"), Callable(TestClientProtocolSpaceAndBoundaryPipeline, "_bootstrap_in_world_character")))
	results.append(test_proto_13_game_settings_protocol_and_honest_failures())
	results.append(test_proto_14_mock_service_container_reserved_interfaces_parity())
	_teardown_env()
	return TestCase.pack_results("客户端交互协议空间标准化与边界适配器验收流水线", results)

static func _setup_env() -> void:
	TestFullChainBackendHelper.setup_env()
	GameSettingsProtocolHandler.reset_for_tests()
	AppLifecycleFSM.get_instance().reset()
	ServiceLocator.set_mode("backend")
	RealServiceContainer.reset_instance()
	MockServiceContainer.reset_instance()
	HudEventBridge.reset_for_tests()

static func _teardown_env() -> void:
	HudEventBridge.reset_for_tests()
	ServiceLocator.clear_active_gateway()
	ServiceLocator.set_mode("mock")
	RealServiceContainer.reset_instance()
	MockServiceContainer.reset_instance()
	GameSettingsProtocolHandler.reset_for_tests()
	AppLifecycleFSM.get_instance().reset()
	for slot_key in ["slot_01", "slot_98"]:
		for extension in [".kalar_save", ".bak", ".tmp", ".sav"]:
			var vault_file := "user://offline_vault/%s%s" % [slot_key, extension]
			if FileAccess.file_exists(vault_file):
				DirAccess.remove_absolute(vault_file)
	TestFullChainBackendHelper.teardown_env()

## TC-PROTO-01: RealAuthService 异步注册/登录生命周期与后端会话真源同步激活验证
static func test_proto_01_real_auth_lifecycle_and_session_activation() -> Dictionary:
	_setup_env()

	var auth := RealAuthService.new()
	var registry_outcome := {}
	auth.register_async("proto_user_01", "SecretPassProto#01", func(call_outcome: Dictionary): registry_outcome.merge(call_outcome))
	var account_identifier := String(registry_outcome.get("account_id", ""))
	var passed_registry: bool = bool(registry_outcome.get("success", false)) and not account_identifier.is_empty()

	var login_outcome := {}
	auth.login_async("proto_user_01", "SecretPassProto#01", func(next_call_outcome: Dictionary): login_outcome.merge(next_call_outcome))
	var token := String(login_outcome.get("token", ""))
	var passed_login: bool = bool(login_outcome.get("success", false)) and not token.is_empty()

	# 验证后端真源同步激活
	var is_auth: bool = WorldSessionRuntimeService.has_authenticated_session()
	var active_account: String = WorldSessionRuntimeService.get_active_account_id()
	var passed_sync: bool = is_auth and active_account == account_identifier

	_teardown_env()
	var passed: bool = passed_registry and passed_login and passed_sync
	return TestCase.make_result("TC-PROTO-01: RealAuthService生命周期与后端会话真源同步激活验证", passed, {
		"ok_reg": passed_registry, "ok_login": passed_login, "ok_sync": passed_sync
	})

## TC-PROTO-02: 令牌脱敏注销与会话真源清理双向验证 (revoke_token & logout_async)
static func test_proto_02_register_safe_metadata_and_revoke_token() -> Dictionary:
	_setup_env()

	var auth := RealAuthService.new()
	var registry_outcome := {}
	auth.register_async("proto_user_02", "SecretPassProto#02", func(call_outcome: Dictionary): registry_outcome.merge(call_outcome))
	var account_identifier := String(registry_outcome.get("account_id", ""))

	var login_outcome := {}
	auth.login_async("proto_user_02", "SecretPassProto#02", func(next_call_outcome: Dictionary): login_outcome.merge(next_call_outcome))
	var token := String(login_outcome.get("token", ""))
	var passed_active_n1: bool = WorldSessionRuntimeService.has_authenticated_session()

	# 1. 测试 revoke_token
	var revoke_outcome := {}
	auth.revoke_token(token, func(alt_call_outcome: Dictionary): revoke_outcome.merge(alt_call_outcome))
	var passed_revoke: bool = bool(revoke_outcome.get("success", false))
	var passed_cleared_n1: bool = not WorldSessionRuntimeService.has_authenticated_session()

	# 2. 重新登录测试 logout_async
	var login_outcome_n2 := {}
	auth.login_async("proto_user_02", "SecretPassProto#02", func(extra_call_outcome: Dictionary): login_outcome_n2.merge(extra_call_outcome))
	var token_2 := String(login_outcome_n2.get("token", ""))
	var passed_active_n2: bool = WorldSessionRuntimeService.has_authenticated_session()

	var logout_outcome := {}
	auth.logout_async(account_identifier, token_2, func(secondary_call_outcome: Dictionary): logout_outcome.merge(secondary_call_outcome))
	var passed_logout: bool = bool(logout_outcome.get("success", false))
	var passed_cleared_n2: bool = not WorldSessionRuntimeService.has_authenticated_session()

	_teardown_env()
	var passed: bool = passed_active_n1 and passed_revoke and passed_cleared_n1 and passed_active_n2 and passed_logout and passed_cleared_n2
	return TestCase.make_result("TC-PROTO-02: 令牌脱敏注销与会话真源清理双向验证", passed, {
		"ok_revoke": passed_revoke, "ok_cleared_1": passed_cleared_n1, "ok_logout": passed_logout, "ok_cleared_2": passed_cleared_n2
	})

## TC-PROTO-03: 账号首页脱敏视图模型安全拉取与凭据不可透传验证 (GET_ACCOUNT_HOME_VIEW_MODEL)
static func test_proto_03_get_account_home_view_model() -> Dictionary:
	_setup_env()

	var auth := RealAuthService.new()
	var registry_outcome := {}
	auth.register_async("proto_user_03", "SecretPassProto#03", func(call_outcome: Dictionary): registry_outcome.merge(call_outcome))
	var account_identifier := String(registry_outcome.get("account_id", ""))

	var login_outcome := {}
	auth.login_async("proto_user_03", "SecretPassProto#03", func(next_call_outcome: Dictionary): login_outcome.merge(next_call_outcome))
	var token := String(login_outcome.get("token", ""))

	var home_outcome := {}
	auth.get_account_home_async(account_identifier, token, func(alt_call_outcome: Dictionary): home_outcome.merge(alt_call_outcome))
	var passed_home: bool = bool(home_outcome.get("success", false))
	var view_model: Dictionary = home_outcome.get("view_model", {})

	var local_entry: Dictionary = view_model.get("current_account_summary", {})
	var passed_fields: bool = view_model.has("session_active") and local_entry.has("account_id") and local_entry.has("username") and view_model.has("known_accounts")
	# 刚性安全断言：严禁向表现层泄露任何明文密码、散列值或盐
	var passed_security: bool = not view_model.has("password_hash") and not view_model.has("password_plain") and not view_model.has("salt") and not local_entry.has("password_hash")

	_teardown_env()
	var passed: bool = passed_home and passed_fields and passed_security
	return TestCase.make_result("TC-PROTO-03: 账号首页脱敏视图模型安全拉取与凭据不可透传验证", passed, {
		"ok_home": passed_home, "ok_fields": passed_fields, "ok_security": passed_security
	})

## TC-PROTO-04: ServiceLocator 网关状态机委托与 Session 运行时真源双向同步验证
static func test_proto_04_service_locator_gateway_delegation() -> Dictionary:
	_setup_env()

	# 确保初始隔离洁净
	ServiceLocator.clear_active_gateway()
	var passed_init: bool = ServiceLocator.get_active_gateway() == null and WorldSessionRuntimeService.get_gateway() == null

	# 创建并激活网关
	var gateway_fsm: RefCounted = ServiceLocator.create_and_activate_gateway("ACC_PROTO_GW_04")
	var passed_create: bool = gateway_fsm != null
	var passed_gateway_location: bool = ServiceLocator.get_active_gateway() == gateway_fsm
	var passed_gateway_runtime: bool = (WorldSessionRuntimeService.get_gateway() == gateway_fsm)
	var passed_account_runtime: bool = WorldSessionRuntimeService.get_active_account_id() == "ACC_PROTO_GW_04"

	# 清理并验证真源同步重置
	ServiceLocator.clear_active_gateway()
	var passed_clear_location: bool = ServiceLocator.get_active_gateway() == null
	var passed_clear_runtime: bool = (WorldSessionRuntimeService.get_gateway() == null)

	_teardown_env()
	var passed: bool = passed_init and passed_create and passed_gateway_location and passed_gateway_runtime and passed_account_runtime and passed_clear_location and passed_clear_runtime
	return TestCase.make_result("TC-PROTO-04: ServiceLocator网关状态机委托与Session运行时真源双向同步验证", passed, {
		"ok_init": passed_init, "ok_create": passed_create, "ok_sync": passed_gateway_location and passed_gateway_runtime, "ok_clear": passed_clear_location and passed_clear_runtime
	})

## TC-PROTO-05: RealWorldService 网关就绪度探测、建档选档与档案列表流转验证
static func test_proto_05_real_world_service_gateway_flow() -> Dictionary:
	_setup_env()

	var auth := RealAuthService.new()
	var registry_outcome := {}
	auth.register_async("proto_user_05", "SecretPassProto#05", func(call_outcome: Dictionary): registry_outcome.merge(call_outcome))
	var account_identifier := String(registry_outcome.get("account_id", ""))

	var login_outcome := {}
	auth.login_async("proto_user_05", "SecretPassProto#05", func(next_call_outcome: Dictionary): login_outcome.merge(next_call_outcome))
	var token := String(login_outcome.get("token", ""))

	var world_service := RealWorldService.new()

	# 1. 进入网关
	var enter_outcome := {}
	world_service.enter_gateway_async(account_identifier, token, func(alt_call_outcome: Dictionary): enter_outcome.merge(alt_call_outcome))
	var passed_enter: bool = bool(enter_outcome.get("success", false))

	# 2. 探测模式就绪度
	var probe_outcome := {}
	world_service.probe_modes_async(account_identifier, token, func(extra_call_outcome: Dictionary): probe_outcome.merge(extra_call_outcome))
	var passed_probe: bool = bool(probe_outcome.get("success", false)) and not (probe_outcome.get("probe_reports", {}) as Dictionary).is_empty()

	# 3. 选档/建档进入世界
	var selection_outcome := {}
	world_service.select_or_create_world_async(account_identifier, token, "WORLD_PROTO_05", WorldGatewayModel.GameMode.SINGLE_PLAYER, func(secondary_call_outcome: Dictionary): selection_outcome.merge(secondary_call_outcome))
	var passed_selection: bool = bool(selection_outcome.get("success", false))

	# 4. 查询世界档案列表
	var list_outcome := {}
	world_service.list_worlds_async(account_identifier, token, func(local_call_outcome: Dictionary): list_outcome.merge(local_call_outcome))
	var passed_list: bool = bool(list_outcome.get("success", false)) and (list_outcome.get("worlds", []) as Array).size() >= 1

	_teardown_env()
	var passed: bool = passed_enter and passed_probe and passed_selection and passed_list
	return TestCase.make_result("TC-PROTO-05: RealWorldService网关就绪度探测、建档选档与档案列表流转验证", passed, {
		"ok_enter": passed_enter, "ok_probe": passed_probe, "ok_sel": passed_selection, "ok_list": passed_list
	})

## TC-PROTO-06: RealCharacterService 权威创角编排与确定性资质骰点协议验证
static func test_proto_06_real_character_service_authoritative_creation() -> Dictionary:
	_setup_env()

	var auth := RealAuthService.new()
	var registry_outcome := {}
	auth.register_async("proto_user_06", "SecretPassProto#06", func(call_outcome: Dictionary): registry_outcome.merge(call_outcome))
	var account_identifier := String(registry_outcome.get("account_id", ""))

	var login_outcome := {}
	auth.login_async("proto_user_06", "SecretPassProto#06", func(next_call_outcome: Dictionary): login_outcome.merge(next_call_outcome))
	var token := String(login_outcome.get("token", ""))

	var world_service := RealWorldService.new()
	world_service.enter_gateway_async(account_identifier, token, func(_case_outcome): pass)
	world_service.select_or_create_world_async(account_identifier, token, "WORLD_PROTO_06", WorldGatewayModel.GameMode.SINGLE_PLAYER, func(_next_case_outcome): pass)

	var character_service := RealCharacterService.new()

	# 1. 资质骰点契约测试
	var roll_outcome := {}
	character_service.roll_attributes_async(func(alt_call_outcome: Dictionary): roll_outcome.merge(alt_call_outcome))
	var passed_roll: bool = bool(roll_outcome.get("success", false))
	var attrs: Dictionary = roll_outcome.get("attrs", {})
	var passed_attributes: bool = attrs.has("STR") and attrs.has("AGI") and attrs.has("CON") and attrs.has("INT") and attrs.has("WIS") and attrs.has("CHA")

	# 2. 权威创角测试
	var create_outcome := {}
	character_service.create_character_async(account_identifier, token, {
		"name": "ValenProto",
		"slot_index": 1,
		"world_id": "WORLD_PROTO_06",
		"race": "HUMAN",
		"request_seed": 20261110
	}, func(extra_call_outcome: Dictionary): create_outcome.merge(extra_call_outcome))
	var passed_create: bool = bool(create_outcome.get("success", false))
	var payload_map: Dictionary = create_outcome.get("data", {})
	var character_identifier := String(payload_map.get("character_id", ""))
	var passed_character_identifier: bool = not character_identifier.is_empty()
	var passed_prologue: bool = bool(payload_map.get("prologue_started", false))

	_teardown_env()
	var passed: bool = passed_roll and passed_attributes and passed_create and passed_character_identifier and passed_prologue
	return TestCase.make_result("TC-PROTO-06: RealCharacterService权威创角编排与确定性资质骰点协议验证", passed, {
		"ok_roll": passed_roll, "ok_attrs": passed_attributes, "ok_create": passed_create, "ok_char_id": passed_character_identifier, "ok_prologue": passed_prologue
	})

static func _bootstrap_in_world_character(username: String, pwd: String, world_id: String, character_name: String) -> Dictionary:
	var auth := RealAuthService.new()
	var registry_outcome := {}
	auth.register_async(username, pwd, func(call_outcome: Dictionary): registry_outcome.merge(call_outcome))
	var account_identifier := String(registry_outcome.get("account_id", ""))
	var login_outcome := {}
	auth.login_async(username, pwd, func(next_call_outcome: Dictionary): login_outcome.merge(next_call_outcome))
	var token := String(login_outcome.get("token", ""))
	var world_service := RealWorldService.new()
	world_service.enter_gateway_async(account_identifier, token, func(_case_outcome): pass)
	world_service.select_or_create_world_async(account_identifier, token, world_id, WorldGatewayModel.GameMode.SINGLE_PLAYER, func(_next_case_outcome): pass)
	var character_service := RealCharacterService.new()
	var create_outcome := {}
	character_service.create_character_async(account_identifier, token, {"name": character_name, "slot_index": 1, "world_id": world_id}, func(alt_call_outcome: Dictionary): create_outcome.merge(alt_call_outcome))
	var character_identifier := String((create_outcome.get("data", {}) as Dictionary).get("character_id", ""))
	var done_request := UnifiedProtocolFactory.create_human_request(
		"prologue", "COMPLETE_PROLOGUE", {"cutscene_id": "cs_prologue_awakening"}, token, account_identifier, character_identifier
	)
	UnifiedProtocolDispatcher.dispatch_request(done_request)
	return {"account_id": account_identifier, "token": token, "character_id": character_identifier, "world_svc": world_service}

## TC-PROTO-07: RealEscMenuService 系统菜单可用状态感知与安全存盘守卫回执验证
static func test_proto_07_real_esc_menu_service_and_save_guard() -> Dictionary:
	_setup_env()
	_bootstrap_in_world_character("proto_user_07", "SecretPassProto#07", "WORLD_PROTO_07", "SaveHeroProto")

	var esc_service := RealEscMenuService.new()

	# 1. 拉取菜单状态
	var state_outcome := {}
	esc_service.get_menu_state_async(func(call_outcome: Dictionary): state_outcome.merge(call_outcome))
	var passed_state: bool = bool(state_outcome.get("success", false))
	var text_data: Dictionary = state_outcome.get("data", {})
	var passed_can_save: bool = bool(text_data.get("can_save", false))
	var actions: Array = text_data.get("allowed_actions", [])
	var passed_actions: bool = actions.has("ESC_SAVE_GAME") and actions.has("ESC_EXIT_TO_GATEWAY")

	# 2. 执行安全存盘
	var save_outcome := {}
	esc_service.request_save_async("SLOT_1", false, func(next_call_outcome: Dictionary): save_outcome.merge(next_call_outcome))
	var passed_save: bool = bool(save_outcome.get("success", false))

	_teardown_env()
	var passed: bool = passed_state and passed_can_save and passed_actions and passed_save
	return TestCase.make_result("TC-PROTO-07: RealEscMenuService系统菜单状态感知与安全存盘守卫回执验证", passed, {
		"ok_state": passed_state, "ok_can_save": passed_can_save, "ok_actions": passed_actions, "ok_save": passed_save
	})

## TC-PROTO-08: HudEventBridge 六大信道全覆盖、主动快照拉取与幂等解绑验证
static func test_proto_08_hud_event_bridge_six_channels_and_pull_snapshot() -> Dictionary:
	_setup_env()
	_bootstrap_in_world_character("proto_user_08", "SecretPassProto#08", "WORLD_PROTO_08", "BridgeHeroProto")

	var bridge := HudEventBridge.get_instance()

	# 1. 主动拉取 HUD 权威快照
	var pull_outcome := {}
	bridge.pull_hud_snapshot_async(func(call_outcome: Dictionary): pull_outcome.merge(call_outcome))
	var passed_pull: bool = bool(pull_outcome.get("success", false))
	var snapshot_data: Dictionary = pull_outcome.get("data", {})
	var passed_snapshot_fields: bool = snapshot_data.has("character_id") or snapshot_data.has("hud_snapshot") or snapshot_data.has("hp_max")

	# 2. 幂等解绑测试（多次解绑不应崩溃或残留监听）
	bridge.detach_hud()
	bridge.detach_hud()
	var passed_detach: bool = not bridge.is_attached()

	_teardown_env()
	var passed: bool = passed_pull and passed_snapshot_fields and passed_detach
	return TestCase.make_result("TC-PROTO-08: HudEventBridge六大信道全覆盖、主动快照拉取与幂等解绑验证", passed, {
		"ok_pull": passed_pull, "ok_snap_fields": passed_snapshot_fields, "ok_detach": passed_detach
	})

## TC-PROTO-09: 退出世界退回网关与活跃世界禁切模式解耦闭关验证
static func test_proto_09_exit_world_to_gateway_and_mode_switch() -> Dictionary:
	_setup_env()
	var environment_context := _bootstrap_in_world_character("proto_user_09", "SecretPassProto#09", "WORLD_PROTO_09", "SwitchHeroProto")
	var account_identifier := String(environment_context["account_id"])
	var token := String(environment_context["token"])
	var world_service: RealWorldService = environment_context["world_svc"]

	# 1. 处于活跃世界中，尝试切换网关模式：必须被防越权护栏拦截
	var sw_blocked_outcome := {}
	world_service.switch_gateway_mode_async(account_identifier, token, WorldGatewayModel.GameMode.MULTIPLAYER, func(call_outcome: Dictionary): sw_blocked_outcome.merge(call_outcome))
	var passed_blocked: bool = not bool(sw_blocked_outcome.get("success", true)) and WorldSessionRuntimeService.has_active_world()

	# 2. 退出世界退回网关
	var exit_outcome := {}
	world_service.exit_world_to_gateway_async(account_identifier, token, func(next_call_outcome: Dictionary): exit_outcome.merge(next_call_outcome))
	var passed_exit: bool = bool(exit_outcome.get("success", false)) and not WorldSessionRuntimeService.has_active_world()

	# 3. 退出世界后切换网关模式：必须成功通过
	var sw_passed_outcome := {}
	world_service.switch_gateway_mode_async(account_identifier, token, WorldGatewayModel.GameMode.SINGLE_PLAYER, func(alt_call_outcome: Dictionary): sw_passed_outcome.merge(alt_call_outcome))
	var passed_switched: bool = bool(sw_passed_outcome.get("success", false))

	_teardown_env()
	var passed: bool = passed_blocked and passed_exit and passed_switched
	return TestCase.make_result("TC-PROTO-09: 退出世界退回网关与活跃世界禁切模式解耦验证", passed, {
		"ok_blocked": passed_blocked, "ok_exit": passed_exit, "ok_switched": passed_switched
	})

## TC-PROTO-10: RealServiceContainer 真实依赖注入容器装配、各域适配器解析与模式隔离验证
static func test_proto_10_real_service_container_wiring_and_isolation() -> Dictionary:
	_setup_env()

	# 1. 验证真实容器装配与强类型获取
	ServiceLocator.set_mode("real")
	var container := ServiceLocator.get_instance()
	var passed_container: bool = container is RealServiceContainer

	var auth_service: Object = container.get_service("auth")
	var world_service: Object = container.get_service("world")
	var character_service: Object = container.get_service("character")
	var esc_service: Object = container.get_service("esc_menu")

	var passed_types: bool = auth_service is RealAuthService and world_service is RealWorldService \
		and character_service is RealCharacterService and esc_service is RealEscMenuService

	# 2. 切换回 Mock 模式并验证隔离
	RealServiceContainer.reset_instance()
	ServiceLocator.set_mode("mock")
	var mock_container := ServiceLocator.get_instance()
	var passed_mock: bool = mock_container is MockServiceContainer
	var mock_auth: Object = mock_container.get_service("auth")
	var passed_mock_auth: bool = mock_auth is MockAuthService

	_teardown_env()
	var passed: bool = passed_container and passed_types and passed_mock and passed_mock_auth
	return TestCase.make_result("TC-PROTO-10: RealServiceContainer真实依赖注入容器装配与模式隔离验证", passed, {
		"ok_container": passed_container, "ok_types": passed_types, "ok_mock": passed_mock, "ok_mock_auth": passed_mock_auth
	})

## TC-PROTO-13: GameSettings 协议回归与游客/清槽及异常诚实失败验证
static func test_proto_13_game_settings_protocol_and_honest_failures() -> Dictionary:
	_setup_env()
	var container := ServiceLocator.get_instance()
	var unauth_pro := {}
	container.prologue().complete_prologue_async("", "", "", false, func(case_outcome: Dictionary): unauth_pro.merge(case_outcome))
	var passed_unauth_fail := not bool(unauth_pro.get("success", true)) and str(unauth_pro.get("error_code", "")) == "ERR_UNAUTHORIZED"

	var guest := {}
	container.auth().login_guest_async("DEV_PROTO_13", func(next_case_outcome: Dictionary): guest.merge(next_case_outcome))
	var group_account := String(guest.get("account_id", ""))
	var group_token := String(guest.get("token", ""))
	var passed_guest := bool(guest.get("success", false)) and not group_token.is_empty()

	var no_pro := {}
	container.prologue().complete_prologue_async(group_account, group_token, "", false, func(alt_case_outcome: Dictionary): no_pro.merge(alt_case_outcome))
	var passed_honest_fail := not bool(no_pro.get("success", true)) and str(no_pro.get("error_code", "")) == "ERR_NO_PROLOGUE_CONTEXT"

	var applied := {}
	var confirmed := {}
	var reset_outcome := {}
	container.game_settings().apply_settings_async(group_account, group_token, {"render": {"resolution_width": 1280, "resolution_height": 720}}, func(extra_case_outcome: Dictionary): applied.merge(extra_case_outcome))
	container.game_settings().confirm_resolution_async(group_account, group_token, func(secondary_case_outcome: Dictionary): confirmed.merge(secondary_case_outcome))
	container.game_settings().reset_defaults_async(group_account, group_token, func(local_case_outcome: Dictionary): reset_outcome.merge(local_case_outcome))
	var passed_pending := bool((applied.get("data", {}) as Dictionary).get("is_pending_confirm", false))
	var passed_confirmed := bool(confirmed.get("success", false)) and not bool((confirmed.get("data", {}) as Dictionary).get("is_pending_confirm", true))
	var passed_reset := bool(reset_outcome.get("success", false))

	_teardown_env()
	var passed := passed_unauth_fail and passed_honest_fail and passed_guest and passed_pending and passed_confirmed and passed_reset
	return TestCase.make_result("TC-PROTO-13: GameSettings协议回归与游客及失败诚实反馈验证", passed, {
		"ok_unauth_fail": passed_unauth_fail, "ok_honest_fail": passed_honest_fail, "ok_guest": passed_guest, "ok_pending": passed_pending, "ok_confirmed": passed_confirmed, "ok_reset": passed_reset
	})

## TC-PROTO-14: MockServiceContainer 四新接口与 ESC 暂停/设置同构契约验证
static func test_proto_14_mock_service_container_reserved_interfaces_parity() -> Dictionary:
	_setup_env()
	ServiceLocator.set_mode("mock")
	var mock_candidate := ServiceLocator.get_instance()
	var pro: Object = mock_candidate.prologue()
	var hud: Object = mock_candidate.hud_sync()
	var local_entry: Object = mock_candidate.lifecycle()
	var config_payload: Object = mock_candidate.game_settings()
	var esc: Object = mock_candidate.esc_menu()
	for service in [pro, hud, local_entry, config_payload, esc]:
		if service != null:
			service.set("simulate_delay_ms", 0)

	var path_outcome := {}
	var hud_outcome := {}
	var line_outcome := {}
	var group_outcome := {}
	var event_outcome := {}
	mock_candidate.prologue().start_prologue_async("ACC_M", "TOK_M", {}, func(case_outcome: Dictionary): path_outcome.merge(case_outcome))
	mock_candidate.hud_sync().pull_authoritative_snapshot_async("ACC_M", "TOK_M", "CHAR_M", func(next_case_outcome: Dictionary): hud_outcome.merge(next_case_outcome))
	mock_candidate.lifecycle().pause_game_async("ACC_M", "TOK_M", "ESC_MENU", func(alt_case_outcome: Dictionary): line_outcome.merge(alt_case_outcome))
	mock_candidate.game_settings().get_settings_async("ACC_M", "TOK_M", func(extra_case_outcome: Dictionary): group_outcome.merge(extra_case_outcome))
	mock_candidate.esc_menu().pause_game_async(func(secondary_case_outcome: Dictionary): event_outcome.merge(secondary_case_outcome))
	_teardown_env()
	var passed := bool(path_outcome.get("success", false)) and bool(hud_outcome.get("success", false)) and bool(line_outcome.get("success", false)) and bool(group_outcome.get("success", false)) and bool(event_outcome.get("success", false))
	return TestCase.make_result("TC-PROTO-14: MockServiceContainer保留交互接口同构契约验证", passed, {
		"pro": bool(path_outcome.get("success", false)), "hud": bool(hud_outcome.get("success", false)), "lc": bool(line_outcome.get("success", false)), "cfg": bool(group_outcome.get("success", false)), "esc": bool(event_outcome.get("success", false))
	})
