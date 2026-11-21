# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/services/gameplay_social_protocol_handler.gd
# 架构定位: Domain Protocol Action Handler / Social, Save, Misc & GM Domains
# 依赖与触发: 上游: UnifiedProtocolDispatcher | 下游: WorldSessionRuntimeService, OrganizationGovernanceSolver, WorldArchiveRepository
# 职责说明: 承接 mail/guild/misc_edge/system_save/gm_command 统一协议动作并持久化/同步后端权威状态。
# 退出语义与设计依据: 统一协议全域路由与持久化会话状态契约 (Inv-FE-BE-CONTRACT-1)
# ==============================================================================

## GameplaySocialProtocolHandler：社交、邮箱、杂项、存档与 GM 指令统一协议分发处理器
class_name GameplaySocialProtocolHandler
extends RefCounted

static var _mail_drafts: Array = []
static var _sent_mails: Array = []
static var _registered_names: Dictionary = {}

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
		var mail_record := {
			"mail_id": "MAIL_" + str(_sent_mails.size() + 1),
			"recipient": str(payload_map.get("recipient", "")),
			"subject": str(payload_map.get("subject", "")),
			"body": str(payload_map.get("body", "")),
			"attachment_keys": payload_map.get("attachment_keys", []),
			"is_read": true,
			"is_claimed": false,
		}
		_sent_mails.append(mail_record)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"mail": mail_record, "sent_count": _sent_mails.size()}, "protocol.social.mail_sent_ok")
	if action_type == GameplaySocialProtocol.ACTION_CLAIM_MAIL:
		if WorldSessionRuntimeService.has_active_world():
			WorldSessionRuntimeService.apply_mutation_and_sync({"unread_mail_delta": - 1}, -1, false)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"action": action_type}, "protocol.social.mail_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 处理公会权限核验与成员管理动作
static func _handle_guild(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	if action_type == GameplaySocialProtocol.ACTION_CHECK_PERMISSION or action_type == GameplaySocialProtocol.ACTION_MANAGE_MEMBER:
		var operator_role := str(payload_map.get("operator_role", "MEMBER")).to_upper()
		var guild_entity := OrganizationAggregate.new()
		guild_entity.member_roster["OPERATOR"] = {
			"role": OrganizationAggregate.GuildRole.GUILD_MASTER if operator_role in ["LEADER", "MASTER", "GUILD_MASTER"] else OrganizationAggregate.GuildRole.NOVICE
		}
		var allowed := OrganizationGovernanceSolver.can_perform_action(guild_entity, "OPERATOR", str(payload_map.get("permission_action", "KICK_MEMBER")))
		var guild_payload := {"allowed": allowed, "target": str(payload_map.get("member_id", ""))}
		if allowed:
			return UnifiedProtocolFactory.create_ok_with_key(request_id, guild_payload, "protocol.social.guild_ok")
		return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_GUILD_PERMISSION_DENIED, {}, guild_payload)
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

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
	var slot_identifier := str(payload_map.get("slot_id", WorldSessionRuntimeService.get_active_slot_id()))
	if action_type == GameplaySocialProtocol.ACTION_SAVE_TO_SLOT or action_type == GameplaySocialProtocol.ACTION_EXPORT_SLOT:
		var world_identifier := WorldSessionRuntimeService.get_active_world_id()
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
		if not world_identifier.is_empty():
			WorldArchiveRepository.get_instance().save_all()
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"slot_id": slot_identifier, "saved": true}, "protocol.social.save_commit_ok")
	if action_type == GameplaySocialProtocol.ACTION_REDEEM_CDKEY:
		var voucher_code := str(payload_map.get("code", "")).strip_edges().to_upper()
		if voucher_code.is_empty() or voucher_code.length() < 4:
			return UnifiedProtocolFactory.create_response(request_id, false, {}, "INVALID_CODE", GameConfig.resolve_i18n_text("protocol.social.voucher_invalid"), {}, "protocol.social.voucher_invalid")
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"code": voucher_code, "redeemed_at": Time.get_datetime_string_from_system(false, true)}, "protocol.social.voucher_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 解析并校验内置 GM 控制台指令动作
static func _handle_gm_command(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	if action_type == GameplaySocialProtocol.ACTION_EXECUTE_GM_COMMAND:
		var command_line := str(payload_map.get("command", "")).strip_edges()
		if command_line.is_empty():
			return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_EMPTY_GM_COMMAND)
		var clean_token := command_line.trim_prefix("/").split(" ", false)[0]
		var command_known := (clean_token in GmCommandCatalog.BUILTIN_COMMANDS) or (clean_token in ["heal", "tp", "set_level", "add_gold", "help"])
		var command_payload := {"command": command_line, "token": clean_token}
		if command_known:
			return UnifiedProtocolFactory.create_ok_with_key(request_id, command_payload, "protocol.social.gm_ok")
		return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_UNKNOWN_GM_COMMAND, {"token": clean_token}, command_payload)
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 导出社交与系统域运行时状态快照（邮件草稿、已发送记录及已注册角色名录）
static func export_runtime_social_state() -> Dictionary:
	return {
		"mail_drafts": _mail_drafts.duplicate(true),
		"sent_mails": _sent_mails.duplicate(true),
		"registered_names": _registered_names.duplicate(true)
	}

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

## 清空社交与系统域进程级运行时缓存（供退出世界与测试隔离复用）
static func clear_runtime_state() -> void:
	_mail_drafts.clear()
	_sent_mails.clear()
	_registered_names.clear()
