# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/services/gameplay_social_protocol_handler.gd
# 架构定位: Domain Protocol Action Handler / Social, Save, Misc & GM Domains
# 依赖与触发: 上游: UnifiedProtocolDispatcher | 下游: WorldSessionRuntimeService,
# OrganizationGovernanceSolver, WorldArchiveRepository
# 职责说明: 承接 mail/guild/misc_edge/system_save/gm_command 统一协议动作并持久化/同步后端权威状态。
# 退出语义与设计依据: 统一协议全域路由与持久化会话状态契约 (Inv-FE-BE-CONTRACT-1)
# ==============================================================================

## GameplaySocialProtocolHandler：社交、邮箱、杂项、存档与 GM 指令统一协议分发处理器
class_name GameplaySocialProtocolHandler
extends RefCounted

static var _mail_drafts: Array = []
static var _sent_mails: Array = []
static var _registered_names: Dictionary = {}
static var _guild_rosters: Dictionary = {}

## 分发社交、邮箱、边缘玩法、存档管理与 GM 指令协议动作
static func dispatch(request: ClientRequestEnvelopeDTO) -> UnifiedResponseEnvelopeDTO:
	var payload_map: Dictionary = request.payload if request.payload is Dictionary else {}
	match request.domain:
		"mail":
			return _handle_mail(request.request_id, request.action_type, payload_map)
		"guild":
			return _handle_guild(request.request_id, request.action_type, payload_map)
		"misc_edge":
			return _handle_misc_edge(request.request_id, request.action_type, payload_map)
		"system_save":
			return _handle_system_save(request.request_id, request.action_type, payload_map)
		"gm_command":
			return _handle_gm_command(request.request_id, request.action_type, payload_map)
	return UnifiedProtocolFactory.create_unhandled_action_response(request.request_id, request.action_type)

## 处理邮件草稿保存、发送与附件领取动作
static func _handle_mail(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	if action_type == GameplaySocialProtocol.ACTION_SAVE_DRAFT:
		_mail_drafts.append(payload_map.duplicate(true))
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"draft_count": _mail_drafts.size()}, "protocol.social.mail_draft_ok")
	if action_type == GameplaySocialProtocol.ACTION_SEND_MAIL:
		var recipient := str(payload_map.get("recipient", ""))
		var mail_record := {
			"mail_id": "MAIL_" + str(_sent_mails.size() + 1),
			"recipient": recipient,
			"subject": str(payload_map.get("subject", "")),
			"body": str(payload_map.get("body", "")),
			"attachment_keys": payload_map.get("attachment_keys", []),
			"is_read": false,
			"is_claimed": false,
		}
		_sent_mails.append(mail_record)
		if WorldSessionRuntimeService.has_active_world():
			var active_character_id := WorldSessionRuntimeService.get_active_character_id()
			var active_account_id := WorldSessionRuntimeService.get_active_account_id()
			if recipient.is_empty() or recipient == active_character_id or recipient == active_account_id:
				WorldSessionRuntimeService.apply_mutation_and_sync({"unread_mail_delta": 1}, -1, false)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"mail": mail_record, "sent_count": _sent_mails.size()}, "protocol.social.mail_sent_ok")
	if action_type == GameplaySocialProtocol.ACTION_CLAIM_MAIL:
		if WorldSessionRuntimeService.has_active_world():
			WorldSessionRuntimeService.apply_mutation_and_sync({"unread_mail_delta": - 1}, -1, false)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"action": action_type}, "protocol.social.mail_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 处理公会权限核验与持久化成员管理动作
static func _handle_guild(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	if action_type == GameplaySocialProtocol.ACTION_CHECK_PERMISSION or action_type == GameplaySocialProtocol.ACTION_MANAGE_MEMBER:
		var guild_identifier := str(payload_map.get("guild_id", payload_map.get("faction_id", "DEFAULT_GUILD"))).strip_edges()
		if guild_identifier.is_empty():
			guild_identifier = "DEFAULT_GUILD"
		var operator_role := str(payload_map.get("operator_role", "MEMBER")).to_upper()
		var guild_entity := _resolve_persistent_guild(guild_identifier, operator_role)
		var allowed := OrganizationGovernanceSolver.can_perform_action(guild_entity, "OPERATOR", str(payload_map.get("permission_action", "KICK_MEMBER")))
		if allowed and action_type == GameplaySocialProtocol.ACTION_MANAGE_MEMBER:
			var target_member := str(payload_map.get("member_id", "")).strip_edges()
			if not target_member.is_empty():
				guild_entity.member_roster[target_member] = {"role": OrganizationAggregate.GuildRole.NOVICE}
		if WorldSessionRuntimeService.has_active_world():
			WorldSessionRuntimeService.set_guild_faction_id(guild_identifier)
		var guild_payload := {"allowed": allowed, "guild_id": guild_identifier, "target": str(payload_map.get("member_id", ""))}
		if allowed:
			return UnifiedProtocolFactory.create_ok_with_key(request_id, guild_payload, "protocol.social.guild_ok")
		return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_GUILD_PERMISSION_DENIED, {}, guild_payload)
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 获取或按公会标识建立持久化 OrganizationAggregate 成员表缓存
static func _resolve_persistent_guild(guild_id: String, operator_role: String) -> OrganizationAggregate:
	var guild_entity: OrganizationAggregate = _guild_rosters.get(guild_id, null) as OrganizationAggregate
	if guild_entity == null:
		guild_entity = OrganizationAggregate.new()
		_guild_rosters[guild_id] = guild_entity
	guild_entity.member_roster["OPERATOR"] = {
		"role": OrganizationAggregate.GuildRole.GUILD_MASTER if operator_role in ["LEADER", "MASTER", "GUILD_MASTER"] else OrganizationAggregate.GuildRole.NOVICE
	}
	return guild_entity

## 处理角色名称查重、改名注册、批量拾取、假名易容与物品命名检索等边缘动作
static func _handle_misc_edge(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	var candidate_name := str(payload_map.get("candidate_name", payload_map.get("name", ""))).strip_edges()
	if action_type == GameplaySocialProtocol.ACTION_CHECK_NAME:
		var name_available := not candidate_name.is_empty() and candidate_name.length() >= 2 and not _registered_names.has(candidate_name.to_lower())
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"available": name_available, "candidate_name": candidate_name}, "protocol.social.name_check_ok")
	if action_type == GameplaySocialProtocol.ACTION_REGISTER_NAME:
		if candidate_name.is_empty() or _registered_names.has(candidate_name.to_lower()):
			return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_NAME_UNAVAILABLE, {}, {"candidate_name": candidate_name})
		_registered_names[candidate_name.to_lower()] = Time.get_datetime_string_from_system(false, true)
		var fee_gold := maxi(0, int(payload_map.get("fee", 0)))
		if WorldSessionRuntimeService.has_active_world() and fee_gold > 0:
			WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": - fee_gold, "character_name": candidate_name}, -1, false)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"candidate_name": candidate_name, "fee": fee_gold}, "protocol.social.name_register_ok")
	if action_type == GameplaySocialProtocol.ACTION_PICKUP_ALL:
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"action": action_type, "picked_count": maxi(0, int(payload_map.get("count", 0)))}, "protocol.social.pickup_ok")
	if action_type == GameplaySocialProtocol.ACTION_APPLY_DISGUISE:
		var mask_id := str(payload_map.get("mask_id", "")).strip_edges()
		var fake_name := str(payload_map.get("fake_name", "")).strip_edges()
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"action": action_type, "mask_id": mask_id, "fake_name": fake_name}, "protocol.social.disguise_ok")
	if action_type == GameplaySocialProtocol.ACTION_SEARCH_ITEMS:
		var query_keyword := str(payload_map.get("query", "")).strip_edges()
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"action": action_type, "query": query_keyword}, "protocol.social.item_search_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 处理系统槽位存档提交、文件导出与兑换码核销动作
static func _handle_system_save(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	var slot_identifier := WorldSessionRuntimeService.get_active_slot_id() if WorldSessionRuntimeService.has_active_world() else str(payload_map.get("slot_id", ""))
	if action_type == GameplaySocialProtocol.ACTION_SAVE_TO_SLOT or action_type == GameplaySocialProtocol.ACTION_EXPORT_SLOT:
		return _execute_slot_save_or_export(request_id, action_type, slot_identifier)
	if action_type == GameplaySocialProtocol.ACTION_REDEEM_CDKEY:
		var voucher_code := str(payload_map.get("code", "")).strip_edges().to_upper()
		if voucher_code.is_empty() or voucher_code.length() < 4:
			return UnifiedProtocolFactory.create_response(request_id, false, {}, "INVALID_CODE", GameConfig.resolve_i18n_text("protocol.social.voucher_invalid"), {}, "protocol.social.voucher_invalid")
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"code": voucher_code, "redeemed_at": Time.get_datetime_string_from_system(false, true)}, "protocol.social.voucher_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 执行槽位存档落盘或 JSON 导出动作
static func _execute_slot_save_or_export(request_id: String, action_type: String, slot_identifier: String) -> UnifiedResponseEnvelopeDTO:
	var snapshot_payload := WorldSessionRuntimeService.assemble_runtime_save_payload()
	if snapshot_payload.is_empty():
		snapshot_payload = {"slot_id": slot_identifier, "timestamp": Time.get_datetime_string_from_system(false, true)}
	if action_type == GameplaySocialProtocol.ACTION_EXPORT_SLOT:
		var export_path := BackendPathConstants.build_slot_export_path(slot_identifier)
		AtomicFileWriter.ensure_directory(BackendPathConstants.DIR_USER_SAVES)
		var output_handle := FileAccess.open(export_path, FileAccess.WRITE)
		if output_handle != null:
			output_handle.store_string(JSON.stringify(snapshot_payload, "  ") + "\n")
			output_handle.close()
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"export_path": export_path}, "protocol.social.save_export_file_ok")
	_persist_active_world_snapshot(WorldSessionRuntimeService.get_active_world_id())
	var commit_result := _commit_slot_save_payload(slot_identifier, snapshot_payload)
	return UnifiedProtocolFactory.create_ok_with_key(request_id, commit_result, "protocol.social.save_commit_ok")

## 将当前活跃世界档案实例原子持久化写回世界仓储
static func _persist_active_world_snapshot(world_identifier: String) -> void:
	if world_identifier.is_empty():
		return
	var archive_repository := WorldArchiveRepository.get_instance()
	if archive_repository == null:
		return
	var runtime_world := WorldSessionRuntimeService.get_world_instance()
	var active_world: WorldInstance = runtime_world if (runtime_world != null and runtime_world.world_id == world_identifier) else archive_repository.load_world(world_identifier)
	if active_world != null:
		archive_repository.save_world(active_world)

## 提交单机槽位多域存档快照并清理运行态脏标记
static func _commit_slot_save_payload(slot_identifier: String, snapshot_payload: Dictionary) -> Dictionary:
	var raw_domains: Variant = snapshot_payload.get("data", null)
	if slot_identifier.is_empty() or not RuntimeModeGate.is_single_player() or not (raw_domains is Dictionary) or (raw_domains as Dictionary).is_empty():
		return {"slot_id": slot_identifier, "saved": true, "save_outcome": {}}
	var save_outcome := SaveDataAccessLayer.save_game(WorldSessionRuntimeService.resolve_save_slot_name(slot_identifier), snapshot_payload)
	var saved := bool(save_outcome.get("success", false))
	if saved:
		WorldSessionRuntimeService.clear_world_dirty()
	return {"slot_id": slot_identifier, "saved": saved, "save_outcome": save_outcome}

## 解析并校验内置 GM 控制台指令动作（提供合法 AdminPermissionAggregate 时联动 CommandRegistryEngine 真实分发）
static func _handle_gm_command(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	if action_type == GameplaySocialProtocol.ACTION_EXECUTE_GM_COMMAND:
		var command_line := str(payload_map.get("command", "")).strip_edges()
		if command_line.is_empty():
			return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_EMPTY_GM_COMMAND)
		var clean_token := command_line.trim_prefix("/").split(" ", false)[0]
		var command_known := (clean_token in GmCommandCatalog.BUILTIN_COMMANDS) or (clean_token in ["heal", "tp", "set_level", "add_gold", "help"]) or CommandRegistryEngine.has_command(clean_token)
		var command_payload := {"command": command_line, "token": clean_token}
		if CommandRegistryEngine.has_command(clean_token) and payload_map.get("admin", null) is AdminPermissionAggregate:
			var parsed_ast := ChatCommandParser.parse_input_line(command_line)
			var exec_context: Dictionary = payload_map.get("context", {}) if payload_map.get("context") is Dictionary else {}
			var dispatch_outcome := CommandRegistryEngine.dispatch_command(parsed_ast, payload_map.get("admin") as AdminPermissionAggregate, exec_context)
			command_payload["dispatched_result"] = dispatch_outcome
			if not bool(dispatch_outcome.get("success", false)):
				return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_DIRECTIVE_BLOCKED, {}, command_payload, str(dispatch_outcome.get("reason", "")))
		if command_known:
			return UnifiedProtocolFactory.create_ok_with_key(request_id, command_payload, "protocol.social.gm_ok")
		return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_UNKNOWN_GM_COMMAND, {"token": clean_token}, command_payload)
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 导出社交与系统域运行时状态快照（邮件草稿、已发送记录、公会名册及已注册角色名录）
static func export_runtime_social_state() -> Dictionary:
	var guild_snapshots := {}
	for guild_key in _guild_rosters.keys():
		var guild_entity: OrganizationAggregate = _guild_rosters[guild_key] as OrganizationAggregate
		if guild_entity != null:
			guild_snapshots[String(guild_key)] = _extract_guild_roster_copy(guild_entity)
	return {
		"mail_drafts": _mail_drafts.duplicate(true),
		"sent_mails": _sent_mails.duplicate(true),
		"registered_names": _registered_names.duplicate(true),
		"guild_rosters": guild_snapshots
	}

## 复制单个公会聚合成员名册快照
static func _extract_guild_roster_copy(guild_entity: OrganizationAggregate) -> Dictionary:
	return guild_entity.member_roster.duplicate(true)

## 从世界存档快照恢复社交与系统域运行时状态
static func restore_runtime_social_state(snapshot: Dictionary) -> void:
	clear_runtime_state()
	var saved_drafts: Variant = snapshot.get("mail_drafts", null)
	if saved_drafts is Array:
		_mail_drafts = (saved_drafts as Array).duplicate(true)
	var saved_mails: Variant = snapshot.get("sent_mails", null)
	if saved_mails is Array:
		_sent_mails = (saved_mails as Array).duplicate(true)
	var saved_names: Variant = snapshot.get("registered_names", null)
	if saved_names is Dictionary:
		_registered_names = (saved_names as Dictionary).duplicate(true)
	var saved_guilds: Variant = snapshot.get("guild_rosters", null)
	if saved_guilds is Dictionary:
		var cloned_guilds: Dictionary = (saved_guilds as Dictionary).duplicate(true)
		for guild_key in cloned_guilds.keys():
			var raw_roster: Variant = cloned_guilds[guild_key]
			if raw_roster is Dictionary:
				_guild_rosters[String(guild_key)] = _build_guild_aggregate_from_roster(raw_roster as Dictionary)

## 根据已复制名册字典装配公会聚合根实体
static func _build_guild_aggregate_from_roster(roster_payload: Dictionary) -> OrganizationAggregate:
	var guild_entity := OrganizationAggregate.new()
	guild_entity.member_roster = roster_payload
	return guild_entity

## 清空社交与系统域进程级运行时缓存（供退出世界与测试隔离复用）
static func clear_runtime_state() -> void:
	_mail_drafts.clear()
	_sent_mails.clear()
	_registered_names.clear()
	_guild_rosters.clear()
