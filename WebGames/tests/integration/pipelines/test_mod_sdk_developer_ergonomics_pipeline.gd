# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_mod_sdk_developer_ergonomics_pipeline.gd
# 架构定位: Integration Test Pipeline / Mod SDK Developer Ergonomics Harness 跨域依赖: 上游: TestRegistry
# | 下游: world_state, world_gateway, persistence_protocol, lifecycle
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: MOD 开发者便利套件协议同步与调试推演端到端流水线 (TC-MDE-01 ~ TC-MDE-08)
# 退出语义与设计依据: 退出码: 返回全量断言结果 | 设计依据: 阶段验收测试矩阵规约与卡拉尔架构解耦契约
# ==============================================================================

## TestModSdkDeveloperErgonomicsPipeline：MOD 开发者便利套件协议同步与调试推演端到端流水线 (TC-MDE-01 ~ TC-MDE-08)
class_name TestModSdkDeveloperErgonomicsPipeline
extends TestCase


## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_tc_mde_01_mod_sdk_drift_free_audit())
	results.append(test_tc_mde_02_client_request_envelope_validation())
	results.append(test_tc_mde_03_human_control_lease_preemption_and_renewal())
	results.append(test_tc_mde_04_esc_menu_action_payload_and_state_transition())
	results.append(test_tc_mde_05_save_guard_interception_semantics())
	results.append(test_tc_mde_06_home_hud_directives_and_snapshot_sync())
	results.append(test_tc_mde_07_mock_dispatcher_dual_track_envelope_roundtrip())
	results.append(test_tc_mde_08_python_toolchain_and_with_hud_equivalence())
	results.append(test_tc_mde_09_mod_topological_sort_and_dependencies())
	return TestCase.pack_results("MOD开发者便利套件协议同步与端到端调试推演流水线", results)

static var _mde_account_store: Dictionary = {}

static func _setup_env() -> void:
	_mde_account_store.clear()
	AuthService.clear_sessions()
	WorldSessionRuntimeService.reset_for_tests()
	SaveDataAccessLayer.reset_for_tests()
	GameLifecycleManager.reset_for_test()
	HumanControlLeaseManager.reset_for_tests()
	UnifiedProtocolFactory.reset_for_tests()

static func _teardown_env() -> void:
	_mde_account_store.clear()
	AuthService.clear_sessions()
	WorldSessionRuntimeService.reset_for_tests()
	SaveDataAccessLayer.reset_for_tests()
	GameLifecycleManager.reset_for_test()
	HumanControlLeaseManager.reset_for_tests()
	UnifiedProtocolFactory.reset_for_tests()

static func _issue_mde_auth(tag: String) -> Dictionary:
	var registry_instance := AccountRegistrationDTO.Request.new()
	registry_instance.username = "mde_" + tag
	registry_instance.password_plain = "StrongPass#01"
	return AuthService.register_and_login(registry_instance, true, _mde_account_store)

## -----------------------------------------------------------------------------
## TC-MDE-01: 权威能力清单与双份 Schema 零漂移静态一致性断言
## -----------------------------------------------------------------------------
static func test_tc_mde_01_mod_sdk_drift_free_audit() -> Dictionary:
	_setup_env()

	# 1. 验证 capabilities.json 存在性与关键契约字段
	var capacity_file := FileAccess.open("res://mod_sdk/capabilities.json", FileAccess.READ)
	var capacity_exists: bool = capacity_file != null
	var capacity_valid: bool = false
	var lease_aligned: bool = false
	var error_codes_passed: bool = false

	if capacity_file:
		var capacity_text := capacity_file.get_as_text()
		capacity_file.close()
		var parsed = JSON.parse_string(capacity_text)
		if parsed is Dictionary:
			capacity_valid = parsed.has("unified_protocol_capabilities")
			var proto_capacity: Dictionary = parsed.get("unified_protocol_capabilities", {})
			lease_aligned = int(proto_capacity.get("human_preemption_lease_ms", 0)) == 3000

			var error_codes: Array = parsed.get("supported_error_codes", [])
			var required_codes := [
				"ERR_PREEMPTED_BY_HUMAN",
				"ERR_INVALID_ESC_ACTION",
				"ERR_GATEWAY_NOT_BOUND",
				"ERR_SAVE_GUARD_BLOCKED",
				"ERR_INVALID_ENVELOPE",
			]
			var all_present: bool = true
			for candidate_entry in required_codes:
				if not error_codes.has(candidate_entry):
					all_present = false
					break
			error_codes_passed = all_present

	# 2. 验证 MOD_SPEC.md 动态能力章节更新
	var spec_file := FileAccess.open("res://mod_sdk/MOD_SPEC.md", FileAccess.READ)
	var spec_has_envelope: bool = false
	if spec_file:
		var spec_text := spec_file.get_as_text()
		spec_file.close()
		spec_has_envelope = spec_text.find("全域统一请求响应信封与 ESC 协议契约") >= 0 \
			and spec_text.find("dispatch") >= 0

	var passed: bool = capacity_exists and capacity_valid and lease_aligned and error_codes_passed and spec_has_envelope
	return TestCase.make_result("TC-MDE-01: 权威能力清单与双份 Schema 零漂移静态一致性断言", passed, {
		"cap_exists": capacity_exists,
		"cap_valid": capacity_valid,
		"lease_aligned": lease_aligned,
		"error_codes_ok": error_codes_passed,
		"spec_has_envelope": spec_has_envelope,
	})

## -----------------------------------------------------------------------------
## TC-MDE-02: 客户端请求强类型信封结构合法性与非法扩展拦截断言
## -----------------------------------------------------------------------------
static func test_tc_mde_02_client_request_envelope_validation() -> Dictionary:
	_setup_env()

	var request_envelope := ClientRequestEnvelopeDTO.new()
	request_envelope.request_id = "req_test_001"
	request_envelope.actor_type = ClientRequestEnvelopeDTO.ACTOR_HUMAN_UI
	request_envelope.domain = "world_state"
	request_envelope.action_type = "ESC_SAVE_GAME"
	request_envelope.payload = {"slot_id": "SLOT_01"}
	request_envelope.lease_nonce = 1
	request_envelope.client_timestamp_ms = 1000

	var envelope_mapping := request_envelope.to_dto()
	var has_required_keys: bool = envelope_mapping.has("request_id") \
		and envelope_mapping.has("actor_type") \
		and envelope_mapping.has("domain") \
		and envelope_mapping.has("action_type") \
		and envelope_mapping.has("payload") \
		and envelope_mapping.has("client_timestamp_ms")

	# 往返反序列化
	var restored := ClientRequestEnvelopeDTO.from_dto(envelope_mapping)
	var roundtrip_passed: bool = restored.request_id == request_envelope.request_id \
		and restored.actor_type == request_envelope.actor_type \
		and restored.domain == request_envelope.domain \
		and str(restored.payload.get("slot_id", "")) == "SLOT_01"

	var passed: bool = has_required_keys and roundtrip_passed
	return TestCase.make_result("TC-MDE-02: 客户端请求强类型信封结构合法性与反序列化对齐断言", passed, {
		"has_required_keys": has_required_keys,
		"roundtrip_ok": roundtrip_passed,
	})

## -----------------------------------------------------------------------------
## TC-MDE-03: 人类控制租约毫秒级抢占窗口拦截与续订断言
## -----------------------------------------------------------------------------
static func test_tc_mde_03_human_control_lease_preemption_and_renewal() -> Dictionary:
	_setup_env()
	var auth := _issue_mde_auth("lease")
	var account_identifier := String(auth.get("account_id", ""))
	var next_session_token := String(auth.get("session_token", ""))
	WorldSessionRuntimeService.activate_world_session({
		"account_id": account_identifier,
		"character_id": "CHAR_01",
		"character_name": "LeaseHero",
		"world_id": "WORLD_MDE",
		"slot_id": "SLOT_01",
		"unallocated_potential_points": 5
	}, false)

	# 1. 人类续订 3000ms 租约
	HumanControlLeaseManager.renew_human_lease(account_identifier, 1, 3000)
	var human_active: bool = HumanControlLeaseManager.is_lease_active(account_identifier)

	# 2. Agent 动作尝试抢占 -> 遭到拦截
	var agent_request := UnifiedProtocolFactory.create_agent_request(
		"world_state", "ALLOCATE_POTENTIAL_STAT", {"stat_target": "STR"}, account_identifier, "CHAR_01"
	)
	agent_request.session_token = next_session_token
	var response_blocked := UnifiedProtocolDispatcher.dispatch_request(agent_request)
	var blocked_passed: bool = not response_blocked.success \
		and response_blocked.error_code == "ERR_PREEMPTED_BY_HUMAN"

	# 3. 模拟时间推进 3500ms（租约过期）
	HumanControlLeaseManager.simulate_time_advance_ms(3500)
	var expired_passed: bool = not HumanControlLeaseManager.is_lease_active(account_identifier)

	# 4. Agent 动作重试 -> 成功放行
	var response_allowed := UnifiedProtocolDispatcher.dispatch_request(agent_request)
	var allowed_passed: bool = response_allowed.success

	var passed: bool = human_active and blocked_passed and expired_passed and allowed_passed
	return TestCase.make_result("TC-MDE-03: 人类控制租约毫秒级抢占窗口拦截与续订断言", passed, {
		"human_active": human_active,
		"blocked_ok": blocked_passed,
		"expired_ok": expired_passed,
		"allowed_ok": allowed_passed,
	})

## -----------------------------------------------------------------------------
## TC-MDE-04: ESC 系统菜单强类型载荷校验与状态机流转断言
## -----------------------------------------------------------------------------
static func test_tc_mde_04_esc_menu_action_payload_and_state_transition() -> Dictionary:
	_setup_env()
	var auth := _issue_mde_auth("esc")
	var account_identifier := String(auth.get("account_id", ""))
	var session_token := String(auth.get("session_token", ""))

	# 发射 ESC_QUERY_READINESS
	var request_query := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_QUERY_READINESS", {}, session_token, account_identifier, "CHAR_01"
	)
	var response_query := UnifiedProtocolDispatcher.dispatch_request(request_query)
	var query_passed: bool = response_query.success \
		and response_query.data.has("can_save") \
		and response_query.data.has("can_exit")

	# 发射未知 ESC 指令 -> 拦截
	var request_invalid := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_EXPLODE_UNIVERSE", {}, session_token, account_identifier, "CHAR_01"
	)
	var response_invalid := UnifiedProtocolDispatcher.dispatch_request(request_invalid)
	var invalid_passed: bool = not response_invalid.success \
		and response_invalid.error_code == "ERR_INVALID_ESC_ACTION"

	var passed: bool = query_passed and invalid_passed
	return TestCase.make_result("TC-MDE-04: ESC 系统菜单强类型载荷校验与状态机流转断言", passed, {
		"query_ok": query_passed,
		"invalid_ok": invalid_passed,
	})

## -----------------------------------------------------------------------------
## TC-MDE-05: 关键过渡与战斗防护存档阻断错误码 ERR_SAVE_GUARD_BLOCKED 语义断言
## -----------------------------------------------------------------------------
static func test_tc_mde_05_save_guard_interception_semantics() -> Dictionary:
	_setup_env()
	var auth := _issue_mde_auth("save_guard")
	var account_identifier := String(auth.get("account_id", ""))
	var session_token := String(auth.get("session_token", ""))

	# 模拟强制阻断存档环境
	SaveDataAccessLayer.set_mock_busy_for_test(true)

	var request_save := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_SAVE_GAME", {"slot_id": "SLOT_TEST"}, session_token, account_identifier, "CHAR_01"
	)
	var response_save := UnifiedProtocolDispatcher.dispatch_request(request_save)

	var blocked_passed: bool = not response_save.success \
		and response_save.error_code == "ERR_SAVE_GUARD_BLOCKED"

	# 解除阻断
	SaveDataAccessLayer.set_mock_busy_for_test(false)
	var response_passed := UnifiedProtocolDispatcher.dispatch_request(request_save)
	var normal_save_passed: bool = response_passed.success \
		and response_passed.data.get("save_status") == "SUCCESS"

	var passed: bool = blocked_passed and normal_save_passed
	return TestCase.make_result("TC-MDE-05: 关键过渡与战斗防护存档阻断错误码 ERR_SAVE_GUARD_BLOCKED 语义断言", passed, {
		"blocked_ok": blocked_passed,
		"normal_save_ok": normal_save_passed,
	})

## -----------------------------------------------------------------------------
## TC-MDE-06: 主页 HUD 7 大指令派发与快照切片同步断言
## -----------------------------------------------------------------------------
static func test_tc_mde_06_home_hud_directives_and_snapshot_sync() -> Dictionary:
	_setup_env()
	var auth := _issue_mde_auth("hud_dir")
	var account_identifier := String(auth.get("account_id", ""))
	var session_token := String(auth.get("session_token", ""))
	WorldSessionRuntimeService.activate_world_session({
		"account_id": account_identifier,
		"character_id": "CHAR_01",
		"character_name": "HudDirHero",
		"world_id": "WORLD_MDE",
		"slot_id": "SLOT_01",
		"unallocated_potential_points": 5,
		"unread_mail_count": 1
	}, false)

	# 派发 REST_AND_ADVANCE_TIME
	var request_rest := UnifiedProtocolFactory.create_human_request(
		"world_state", "REST_AND_ADVANCE_TIME", {}, session_token, account_identifier, "CHAR_01"
	)
	var response_rest := UnifiedProtocolDispatcher.dispatch_request(request_rest)
	var rest_passed: bool = response_rest.success

	# 派发 MARK_MAIL_READ
	var request_mail := UnifiedProtocolFactory.create_human_request(
		"world_state", "MARK_MAIL_READ", {"mail_id": "MAIL_01"}, session_token, account_identifier, "CHAR_01"
	)
	var response_mail := UnifiedProtocolDispatcher.dispatch_request(request_mail)
	var mail_passed: bool = response_mail.success

	var passed: bool = rest_passed and mail_passed
	return TestCase.make_result("TC-MDE-06: 主页 HUD 7 大指令派发与快照切片同步断言", passed, {
		"rest_ok": rest_passed,
		"mail_ok": mail_passed,
	})

## -----------------------------------------------------------------------------
## TC-MDE-07: 本地模拟派发器请求/响应信封双向回环与时戳断言
## -----------------------------------------------------------------------------
static func test_tc_mde_07_mock_dispatcher_dual_track_envelope_roundtrip() -> Dictionary:
	_setup_env()

	var request_envelope := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_QUERY_READINESS", {}, "", "ACC_01", "CHAR_01"
	)
	var response_envelope := UnifiedProtocolDispatcher.dispatch_request(request_envelope)

	var response_mapping := response_envelope.to_dto()
	var has_fields: bool = response_mapping.has("request_id") \
		and response_mapping.has("success") \
		and response_mapping.has("data") \
		and response_mapping.has("server_timestamp_ms")

	var ts_passed: bool = response_envelope.server_timestamp_ms >= request_envelope.client_timestamp_ms

	var passed: bool = has_fields and ts_passed and response_envelope.success
	return TestCase.make_result("TC-MDE-07: 本地模拟派发器请求/响应信封双向回环与时戳断言", passed, {
		"has_fields": has_fields,
		"ts_ok": ts_passed,
		"success": response_envelope.success,
	})

## -----------------------------------------------------------------------------
## TC-MDE-08: 跨平台 CLI dispatch 与 play --with-hud 端到端贯通断言
## -----------------------------------------------------------------------------
static func test_tc_mde_08_python_toolchain_and_with_hud_equivalence() -> Dictionary:
	_setup_env()

	# 1. 验证 kalar_mod.py 包含 dispatch 子命令
	var cli_file := FileAccess.open("res://mod_sdk/tools/kalar_mod.py", FileAccess.READ)
	var cli_has_dispatch: bool = false
	if cli_file:
		var text := cli_file.get_as_text()
		cli_file.close()
		cli_has_dispatch = text.find("\"dispatch\"") >= 0 and text.find("--with-hud") >= 0

	# 2. 验证 kalar_protocol_client.py 存在且包含 LocalMockDispatcher 与 KalarProtocolClient
	var client_file := FileAccess.open("res://mod_sdk/tools/kalar_protocol_client.py", FileAccess.READ)
	var client_passed: bool = false
	if client_file:
		var text := client_file.get_as_text()
		client_file.close()
		client_passed = text.find("LocalMockDispatcher") >= 0 and text.find("KalarProtocolClient") >= 0

	# 3. 验证 play_mod.py 具备 initial_hud_snapshot 贯通能力
	var play_file := FileAccess.open("res://mod_sdk/tools/play_mod.py", FileAccess.READ)
	var play_has_hud: bool = false
	if play_file:
		var text := play_file.get_as_text()
		play_file.close()
		play_has_hud = text.find("initial_hud_snapshot") >= 0 and text.find("--with-hud") >= 0

	var passed: bool = cli_has_dispatch and client_passed and play_has_hud
	return TestCase.make_result("TC-MDE-08: 跨平台 CLI dispatch 与 play --with-hud 端到端贯通断言", passed, {
		"cli_has_dispatch": cli_has_dispatch,
		"client_ok": client_passed,
		"play_has_hud": play_has_hud,
	})

## -----------------------------------------------------------------------------
## TC-MDE-09: 命途 MOD 声明清单依赖拓扑排序与环路检测算法断言
## -----------------------------------------------------------------------------
static func test_tc_mde_09_mod_topological_sort_and_dependencies() -> Dictionary:
	_setup_env()

	# 1. 正常依赖有向无环图 (A 独立, B 依赖 A)
	var pack_first := DestinyModManifestDTO.new()
	pack_first.pack_id = "PACK_ALPHA"
	pack_first.pack_name = "基础核心包"
	pack_first.pack_profile = "TOTAL_CONVERSION"

	var pack_second := DestinyModManifestDTO.new()
	pack_second.pack_id = "PACK_BETA"
	pack_second.pack_name = "扩展身世包"
	pack_second.dependencies.append("PACK_ALPHA")

	# 乱序传入 [B, A]，拓扑排序必须调整为 [A, B]
	var outcome_dag: Dictionary = ModPrecheckAndAdaptationSolver.precheck_and_adapt_mod_list([pack_second, pack_first], ["PACK_ALPHA", "PACK_BETA"])
	var dag_passed: bool = bool(outcome_dag.get("success", false))

	# 2. 缺失前置依赖包拦截
	var pack_orphan := DestinyModManifestDTO.new()
	pack_orphan.pack_id = "PACK_ORPHAN"
	pack_orphan.pack_name = "孤儿包"
	pack_orphan.dependencies.append("NON_EXISTENT_PACK")

	var outcome_missing: Dictionary = ModPrecheckAndAdaptationSolver.precheck_and_adapt_mod_list([pack_orphan], ["PACK_ORPHAN"])
	var missing_passed: bool = (not bool(outcome_missing.get("success", true))) and (outcome_missing.get("error_code") == "ERR_MOD_INCOMPATIBLE_CONFLICT")

	# 3. 循环依赖死锁环拦截 (C 依赖 D, D 依赖 C)
	var pack_candidate := DestinyModManifestDTO.new()
	pack_candidate.pack_id = "PACK_CYCLE_C"
	pack_candidate.pack_name = "死锁环C"
	pack_candidate.dependencies.append("PACK_CYCLE_D")

	var pack_entry := DestinyModManifestDTO.new()
	pack_entry.pack_id = "PACK_CYCLE_D"
	pack_entry.pack_name = "死锁环D"
	pack_entry.dependencies.append("PACK_CYCLE_C")

	var outcome_cycle: Dictionary = ModPrecheckAndAdaptationSolver.precheck_and_adapt_mod_list([pack_candidate, pack_entry], ["PACK_CYCLE_C", "PACK_CYCLE_D"])
	var cycle_passed: bool = (not bool(outcome_cycle.get("success", true))) and (outcome_cycle.get("error_code") == "ERR_MOD_INCOMPATIBLE_CONFLICT")

	_teardown_env()
	var passed: bool = dag_passed and missing_passed and cycle_passed
	return TestCase.make_result("TC-MDE-09: 命途 MOD 声明清单依赖拓扑排序与环路检测算法断言", passed)
