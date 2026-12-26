# ==============================================================================
# 模块归属: 单元测试层 (Unit · 跨端协议契约目录治理)
# 文件路径: res://tests/unit/infrastructure/test_backend_contracts_catalog.gd
# 架构定位: Backend Protocol Contracts & Envelope Pool Unit Test Suite
# 依赖与触发: 上游: TestRegistry | 下游: BackendProtocolCatalog, ProtocolEndpointDescriptor,
# UnifiedProtocolFactory, HudEventContract, LifecycleEventContract
# 职责说明: 验证跨端协议目录唯一性与策略完整性、config/infrastructure/contracts.json 端点对等、迁移后信封对象池守恒及事件通道契约非空约束。
# 退出语义与设计依据: 跨端单源协议契约与零堆分配对象池守恒规范 (Inv-UNIFIED-ENVELOPE-1, Inv-ZERO-HEAP-POOL-3)
# ==============================================================================

## TestBackendContractsCatalog：后端对外协议契约目录、端点策略与信封工厂单元测试套件
class_name TestBackendContractsCatalog
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var test_results: Array[Dictionary] = []
	test_results.append(test_catalog_uniqueness_and_policy_integrity())
	test_results.append(test_deferred_descriptor_requires_target_stage())
	test_results.append(test_contracts_json_endpoint_parity())
	test_results.append(test_migrated_envelopes_and_event_contracts())
	test_results.append(test_strict_action_rejection_no_wildcard_pass())
	test_results.append(test_world_state_protocol_snapshot_roundtrip())

	var all_passed: bool = true
	for outcome in test_results:
		if not bool(outcome.get("passed", false)):
			all_passed = false
			break

	BackendProtocolCatalog.reset_cache_for_tests()
	UnifiedProtocolFactory.reset_for_tests()

	return {
		"domain": "后端协议契约目录与防漏接元数据治理",
		"all_passed": all_passed,
		"results": test_results
	}

static func _make_outcome(label: String, violations: Array[String]) -> Dictionary:
	return {
		"test": label,
		"passed": violations.is_empty(),
		"violations": violations
	}

## TC-BPC-01: 验证 BackendProtocolCatalog 复合键唯一、无重复端点且全量策略合法
static func test_catalog_uniqueness_and_policy_integrity() -> Dictionary:
	var violations: Array[String] = []
	BackendProtocolCatalog.reset_cache_for_tests()
	var catalog_check := BackendProtocolCatalog.validate_catalog()
	if not bool(catalog_check.get("valid", false)):
		violations.append("BackendProtocolCatalog.validate_catalog failed: %s" % str(catalog_check.get("errors", [])))
	var all_endpoints := BackendProtocolCatalog.get_all_endpoints()
	if all_endpoints.size() < 80:
		violations.append("Expected at least 80 endpoints in BackendProtocolCatalog, got %d" % all_endpoints.size())
	var esc_state := BackendProtocolCatalog.find_endpoint(EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_GET_MENU_STATE)
	if esc_state == null:
		violations.append("Missing EscMenuProtocol.ACTION_GET_MENU_STATE in BackendProtocolCatalog")
	elif esc_state.ui_wiring_policy != ProtocolEndpointDescriptor.UI_WIRING_REQUIRED or not esc_state.deferred_phase.is_empty():
		violations.append("ESC_GET_MENU_STATE must be marked REQUIRED with empty deferred_phase")
	var auth_login := BackendProtocolCatalog.find_endpoint(AccountProtocol.DOMAIN, AccountProtocol.ACTION_LOGIN_LOCAL)
	if auth_login == null or auth_login.auth_policy != ProtocolEndpointDescriptor.AUTH_ANONYMOUS_ALLOWED:
		violations.append("LOGIN_LOCAL must be registered with AUTH_ANONYMOUS_ALLOWED")
	return _make_outcome("TC-BPC-01: 协议端点目录唯一性与描述符策略完整性", violations)

## TC-BPC-02: 验证缺省 deferred_phase 的非法 DEFERRED 描述符会被 validate_integrity 精确拒绝
static func test_deferred_descriptor_requires_target_stage() -> Dictionary:
	var violations: Array[String] = []
	var invalid_deferred := ProtocolEndpointDescriptor.create_descriptor(
		"account",
		"PROBE_INVALID_DEFERRED",
		"LINK_01_ACCOUNT_AUTH",
		ProtocolEndpointDescriptor.AUTH_REQUIRED,
		ProtocolEndpointDescriptor.ACTOR_HUMAN_ONLY,
		"auth",
		"probe_method",
		ProtocolEndpointDescriptor.UI_WIRING_DEFERRED,
		""
	)
	var validation := invalid_deferred.validate_integrity()
	if bool(validation.get("valid", true)):
		violations.append("Invalid DEFERRED descriptor without deferred_phase unexpectedly passed validation")
	elif not ("ERR_DEFERRED_WITHOUT_PHASE" in validation.get("errors", [])):
		violations.append("Expected ERR_DEFERRED_WITHOUT_PHASE error, got: %s" % str(validation.get("errors", [])))
	return _make_outcome("TC-BPC-02: DEFERRED 端点缺失目标阶段标记拦截校验", violations)

## TC-BPC-03: 验证 BackendProtocolCatalog 与 config/infrastructure/contracts.json 双向端点数量及明细完全对齐
static func test_contracts_json_endpoint_parity() -> Dictionary:
	var violations: Array[String] = []
	var contracts_text := FileAccess.get_file_as_string("res://config/infrastructure/contracts.json")
	var parsed: Variant = JSON.parse_string(contracts_text)
	if not (parsed is Dictionary):
		violations.append("Failed to parse res://config/infrastructure/contracts.json")
		return _make_outcome("TC-BPC-03: contracts.json endpoints 双向一致性", violations)
	var contracts_mapping := parsed as Dictionary
	var json_endpoints: Array = contracts_mapping.get("endpoints", []) if contracts_mapping.get("endpoints") is Array else []
	var catalog_endpoints := BackendProtocolCatalog.get_all_endpoints()
	if json_endpoints.size() != catalog_endpoints.size():
		violations.append("Endpoint count mismatch: json=%d vs catalog=%d" % [json_endpoints.size(), catalog_endpoints.size()])
	var json_by_key: Dictionary = {}
	for entry in json_endpoints:
		if entry is Dictionary:
			var entry_mapping := entry as Dictionary
			var key := "%s:%s" % [str(entry_mapping.get("domain", "")), str(entry_mapping.get("action_type", ""))]
			json_by_key[key] = entry_mapping
	for descriptor in catalog_endpoints:
		var composite_key := descriptor.endpoint_key()
		if not json_by_key.has(composite_key):
			violations.append("contracts.json missing endpoint: " + composite_key)
			continue
		var json_entry := json_by_key[composite_key] as Dictionary
		if str(json_entry.get("ui_wiring_policy", "")) != descriptor.ui_wiring_policy:
			violations.append("ui_wiring_policy mismatch on " + composite_key)
		if str(json_entry.get("auth_policy", "")) != descriptor.auth_policy:
			violations.append("auth_policy mismatch on " + composite_key)
		if str(json_entry.get("boundary_service", "")) != descriptor.boundary_service:
			violations.append("boundary_service mismatch on " + composite_key)
		if str(json_entry.get("boundary_method", "")) != descriptor.boundary_method:
			violations.append("boundary_method mismatch on " + composite_key)
	return _make_outcome("TC-BPC-03: BackendProtocolCatalog 与 contracts.json 端点对等校验", violations)

## TC-BPC-04: 验证迁移后的统一信封对象池借还守恒及事件契约频道常数
static func test_migrated_envelopes_and_event_contracts() -> Dictionary:
	var violations: Array[String] = []
	UnifiedProtocolFactory.reset_for_tests()
	var borrowed_request := UnifiedProtocolFactory.borrow_human_request(
		AccountProtocol.DOMAIN, AccountProtocol.ACTION_LOGIN_LOCAL, {"username": "tester"}
	)
	var borrowed_response := UnifiedProtocolFactory.borrow_response_envelope()
	borrowed_response.request_id = borrowed_request.request_id
	borrowed_response.success = true
	var roundtrip_dto := borrowed_response.to_dto()
	var restored_response := UnifiedResponseEnvelopeDTO.from_dto(roundtrip_dto)
	if restored_response.request_id != borrowed_request.request_id or not restored_response.success:
		violations.append("UnifiedResponseEnvelopeDTO serialization roundtrip mismatch")
	UnifiedProtocolFactory.recycle_request_envelope(borrowed_request)
	UnifiedProtocolFactory.recycle_response_envelope(borrowed_response)
	var stats := UnifiedProtocolFactory.get_pool_stats()
	if int(stats.get("req_borrowed", -1)) != 0 or int(stats.get("resp_borrowed", -1)) != 0:
		violations.append("UnifiedProtocolFactory envelope pool borrow/recycle conservation violated: %s" % str(stats))
	if HudEventContract.channel_hud_snapshot().is_empty() or LifecycleEventContract.CHANNEL_SHUTDOWN_COMPLETED.is_empty():
		violations.append("Event contracts must expose non-empty domain channel identifiers")
	return _make_outcome("TC-BPC-04: 迁移信封对象池借还守恒与事件通道契约校验", violations)

## TC-BPC-05: 验证各玩法与社交处理器严格拦截未登记动作，禁止通配默认放行
static func test_strict_action_rejection_no_wildcard_pass() -> Dictionary:
	var violations: Array[String] = []
	var domain_probes: Array[Array] = [
		["GameplayDomainProtocolHandler", "monster_ecology"],
		["GameplayDomainProtocolHandler", "world_navigation"],
		["GameplaySocialProtocolHandler", "mail"],
		["GameplaySocialProtocolHandler", "guild"],
		["GameplaySocialProtocolHandler", "misc_edge"],
		["GameplaySocialProtocolHandler", "system_save"],
		["GameplaySocialProtocolHandler", "gm_command"]
	]
	for probe in domain_probes:
		var handler_kind := String(probe[0])
		var domain_name := String(probe[1])
		var request_envelope := UnifiedProtocolFactory.create_human_request(domain_name, "PROBE_UNKNOWN_ACTION", {})
		var response_envelope: UnifiedResponseEnvelopeDTO = GameplayDomainProtocolHandler.dispatch(request_envelope) if handler_kind == "GameplayDomainProtocolHandler" else GameplaySocialProtocolHandler.dispatch(request_envelope)
		if response_envelope.success or response_envelope.error_code != BackendErrorCodes.ERR_UNHANDLED_ACTION:
			violations.append("%s:%s accepted unknown action (%s/%s)" % [domain_name, request_envelope.action_type, str(response_envelope.success), response_envelope.error_code])
	return _make_outcome("TC-BPC-05: 全玩法与社交协议域严拒未注册动作（零通配放行）", violations)

## TC-BPC-06: 验证邮件/悬赏/魔导书/称谓名录/首领遭遇随 world_state 快照持久化往返及退世界清零
static func test_world_state_protocol_snapshot_roundtrip() -> Dictionary:
	var violations: Array[String] = []
	WorldSessionRuntimeService.reset_for_tests()
	SaveDataAccessLayer.reset_for_tests()
	WorldSessionRuntimeService.activate_world_session({
		"account_id": "ACC_RT_01",
		"world_id": "WORLD_RT_01",
		"slot_id": "SLOT_RT_01",
		"character_id": "CHAR_RT_01",
		"character_name": "PersistTester"
	}, false)

	var request_quest := UnifiedProtocolFactory.create_human_request("quest", "ACCEPT_BOUNTY", {"quest_id": "Q_RT_1", "next_status": "ACTIVE"})
	GameplayDomainProtocolHandler.dispatch(request_quest)
	var request_book := UnifiedProtocolFactory.create_human_request("grimoire", "PUBLISH_GRIMOIRE", {"book_id": "BOOK_RT_1"})
	GameplayDomainProtocolHandler.dispatch(request_book)
	var request_combat := UnifiedProtocolFactory.create_human_request("combat", "CAST_SKILL", {"target_id": "BOSS_RT_1", "skill_multiplier": 2.0})
	GameplayDomainProtocolHandler.dispatch(request_combat)
	var request_mail := UnifiedProtocolFactory.create_human_request("mail", "SEND_MAIL", {"recipient": "ally", "subject": "Hi", "body": "Body"})
	GameplaySocialProtocolHandler.dispatch(request_mail)
	var request_name := UnifiedProtocolFactory.create_human_request("misc_edge", "REGISTER_NAME", {"candidate_name": "UniqueHeroRT", "fee": 0})
	GameplaySocialProtocolHandler.dispatch(request_name)

	var save_built := WorldSessionRuntimeService.assemble_runtime_save_payload()
	var domains_data: Dictionary = save_built.get("data", {})
	if not domains_data.has("world_state"):
		violations.append("assemble_runtime_save_payload omitted world_state domain")

	WorldSessionRuntimeService.deactivate_world_session()
	var name_check_cleared := GameplaySocialProtocolHandler.dispatch(
		UnifiedProtocolFactory.create_human_request("misc_edge", "CHECK_NAME", {"candidate_name": "UniqueHeroRT"})
	)
	if not bool(name_check_cleared.data.get("available", false)):
		violations.append("Registered disguise names leaked across deactivate_world_session()")

	var restore_outcome := SaveDataAccessLayer.apply_save_data(domains_data, ["world_state"])
	var restored_map: Dictionary = restore_outcome.get("restored", {})
	if not restored_map.has("world_state"):
		violations.append("SaveDataAccessLayer.apply_save_data failed to restore world_state: %s" % str(restore_outcome))

	var quest_after := GameplayDomainProtocolHandler.dispatch(UnifiedProtocolFactory.create_human_request("quest", "GET_QUESTS", {}))
	var quest_states: Dictionary = quest_after.data.get("quest_states", {})
	if String(quest_states.get("Q_RT_1", "")) != "ACTIVE":
		violations.append("Quest state lost after snapshot restore")
	var name_check_restored := GameplaySocialProtocolHandler.dispatch(
		UnifiedProtocolFactory.create_human_request("misc_edge", "CHECK_NAME", {"candidate_name": "UniqueHeroRT"})
	)
	if bool(name_check_restored.data.get("available", true)):
		violations.append("Registered name lost after snapshot restore")
	var social_after := GameplaySocialProtocolHandler.export_runtime_social_state()
	if (social_after.get("sent_mails", []) as Array).size() != 1:
		violations.append("Sent mails count mismatch after snapshot restore")

	WorldSessionRuntimeService.reset_for_tests()
	SaveDataAccessLayer.reset_for_tests()
	return _make_outcome("TC-BPC-06: 玩法与社交运行时状态随 world_state 存盘往返及离世清理校验", violations)
