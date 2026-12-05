# 模块归属: 角色创建与序章领域
# 文件路径: res://backend/domains/character_creation/prologue_checkpoint_service.gd
# 架构定位: 序章检查点持久化服务
# 依赖与触发: 权威创角、序章协议、账号档案及 DAG 会话恢复
# 职责说明: 保存同一账号档位中的角色档案与序章进度，并恢复已提交的运行态
# 退出语义与设计依据: 写失败时保留上一检查点；恢复时验证账号、角色和剧情图归属

## 从账号槽位保存或恢复已提交的序章进度。
class_name PrologueCheckpointService
extends RefCounted

## 用同一个账号快照保存当前剧情节点与已结算的角色档案。
static func store(
	gateway: WorldGatewayFSM,
	context: CharacterPrologueContext,
	profile: CharacterProfile,
	advance_receipt: Dictionary = {}
) -> Dictionary:
	if gateway == null or context == null or profile == null:
		return {"success": false, "error_code": BackendErrorCodes.ERR_NO_PROLOGUE_CONTEXT}
	var account := AccountRepository.get_instance().find_by_id(context.account_id)
	if account == null or gateway.context.account_id != context.account_id:
		return {"success": false, "error_code": BackendDomainErrorCodes.ERR_UNAUTHORIZED}
	var candidate := AccountProfile.deserialize(account.serialize())
	var slot := candidate.save_slot_summaries.get(gateway.context.selected_slot_id) as SaveSlotDTO
	var dag := context.active_dag_session as NarrativeDagExecutionEngine
	if slot == null or slot.character_profile == null or dag == null:
		return {"success": false, "error_code": BackendErrorCodes.ERR_NO_PROLOGUE_CONTEXT}
	if profile.character_id != context.character_id or slot.character_profile.character_id != context.character_id \
		or slot.world_id != gateway.context.selected_world_id or slot.prologue_completed:
		return {"success": false, "error_code": BackendDomainErrorCodes.ERR_UNAUTHORIZED}
	var dag_snapshot := dag.export_session_dto() as NarrativeDagSessionDTO
	var stored_receipts: Variant = slot.prologue_checkpoint.get("advance_receipts", {})
	if not stored_receipts is Dictionary:
		return {"success": false, "error_code": BackendDomainErrorCodes.ERR_SAVE_FAILED}
	var receipts: Dictionary = stored_receipts
	if not advance_receipt.is_empty():
		receipts[advance_receipt["operation_id"]] = advance_receipt
	slot.prologue_checkpoint = {
		"version": 1,
		"context": context.serialize(),
		"dag": dag_snapshot.to_dto(),
		"advance_receipts": receipts
	}
	slot.character_profile = CharacterProfile.deserialize(profile.serialize())
	return AccountRepository.get_instance().save_account(candidate)

## 读取当前账号、世界、档位和角色已经提交的推进回执。
static func read_advance_receipts(gateway: WorldGatewayFSM, context: CharacterPrologueContext) -> Dictionary:
	if gateway == null or gateway.context.account_id != context.account_id \
		or gateway.context.active_character_id != context.character_id:
		return {}
	var account := AccountRepository.get_instance().find_by_id(context.account_id)
	if account == null:
		return {}
	var slot := account.save_slot_summaries.get(gateway.context.selected_slot_id) as SaveSlotDTO
	if slot == null or slot.prologue_completed or slot.character_profile == null \
		or slot.world_id != gateway.context.selected_world_id or slot.character_profile.character_id != context.character_id:
		return {}
	var receipts: Variant = slot.prologue_checkpoint.get("advance_receipts", {})
	return receipts if receipts is Dictionary else {}

## 读取已选档位的检查点，不触发新手奖励或入口节点事件。
static func restore(gateway: WorldGatewayFSM) -> CharacterPrologueContext:
	if gateway == null or gateway.context.active_character_id.is_empty():
		return null
	var account := AccountRepository.get_instance().find_by_id(gateway.context.account_id)
	if account == null:
		return null
	var slot := account.save_slot_summaries.get(gateway.context.selected_slot_id) as SaveSlotDTO
	if slot == null or slot.prologue_completed or slot.character_profile == null \
		or slot.world_id != gateway.context.selected_world_id or slot.character_profile.character_id != gateway.context.active_character_id:
		return null
	var context := _decode_checkpoint(slot.prologue_checkpoint, gateway.get_adapted_mod_manifest())
	if context == null or context.account_id != account.account_id or context.character_id != slot.character_profile.character_id:
		return null
	var profile := CharacterProfile.deserialize(slot.character_profile.serialize())
	WorldSessionRuntimeService.bind_prologue_session(context, profile, context.active_dag_session, context.active_mod_manifest)
	return context

## 还原已验证的检查点并重建 DAG 运行时索引。
static func _decode_checkpoint(checkpoint: Dictionary, manifest: Dictionary) -> CharacterPrologueContext:
	if int(checkpoint.get("version", 0)) != 1:
		return null
	var raw_context: Variant = checkpoint.get("context", null)
	var raw_dag: Variant = checkpoint.get("dag", null)
	if not (raw_context is Dictionary and raw_dag is Dictionary):
		return null
	var context := CharacterPrologueContext.deserialize(raw_context)
	var snapshot := NarrativeDagSessionDTO.from_dto(raw_dag) as NarrativeDagSessionDTO
	var graph := PrologueDagRegistry.resolve_prologue_dag(context.race_id, context.origin_id, manifest)
	var dag := NarrativeDagExecutionEngine.new()
	var outcome := dag.restore_session_dto(snapshot, graph)
	if not bool(outcome.get("success", false)):
		return null
	dag.set_hook_interceptor(Callable(PrologueCutscenePort, "intercept_narrative_hook"))
	context.active_dag_session = dag
	context.active_mod_manifest = manifest
	return context
