# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_gateway/world_gateway_world_catalog_helper.gd
# 架构定位: Domain Support Helper / Gateway Guards, Slot Normalization & World Perturbation Assimilation
# 依赖与触发: 上游: WorldGatewayFSM | 下游: AntiBridgeGuard, CrossWorldPerturbationBroker,
# WorldArchiveRepository, GameConfig | 配置: config/domains/world_gateway.json | 信号: 无
# 职责说明: 为 WorldGatewayFSM 提供模式切换安全守卫预校验、账号存档槽位归一化、世界配置目录加载与虚空扰动片段同化能力。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## WorldGatewayWorldCatalogHelper：Domain Support Helper / Gateway Guards & World Assimilation
class_name WorldGatewayWorldCatalogHelper
extends RefCounted


## 执行选择运行模式前的模组纪律与状态机安全守卫联合校验
static func validate_mode_entry_guards(
    context: WorldGatewayContextDTO,
    target_mode: int,
    active_mods: Array,
    last_probe_reports: Dictionary
) -> Dictionary:
    # 提取目标模式探针报告并校验状态机阶段与模式单向冻结
    var mode_report: Variant = null
    if target_mode == WorldGatewayModel.GameMode.SINGLE_PLAYER:
        mode_report = last_probe_reports.get("single_player", null)
    elif target_mode == WorldGatewayModel.GameMode.MULTIPLAYER:
        mode_report = last_probe_reports.get("multiplayer", null)

    var phase_transition_guard: Dictionary = AntiBridgeGuard.validate_mode_transition(
        context.current_phase,
        WorldGatewayModel.GatewayPhase.MODE_SELECTED,
        context.selected_mode,
        target_mode,
        null
    )
    if not bool(phase_transition_guard.get("allowed", false)):
        return {
            "allowed": false,
            "error_code": str(phase_transition_guard.get("error_code", "SECURITY_ERR_TRANSITION_BLOCKED")),
            "message": str(phase_transition_guard.get("message", "Mode transition was blocked by security guard.")),
            "params": {}
        }

    if context.current_phase != WorldGatewayModel.GatewayPhase.GATEWAY_ENTERED:
        return {
            "allowed": false,
            "error_code": "INVALID_TRANSITION",
            "message": "World gateway is not in entered state; current phase: {current_phase}.",
            "params": {"current_phase": context.current_phase}
        }

    # 校验模组界域纪律与探针就绪/联机资质
    var mod_discipline_result: Dictionary = AntiBridgeGuard.validate_mod_realm_discipline(target_mode, active_mods)
    if not bool(mod_discipline_result.get("allowed", false)):
        return {
            "allowed": false,
            "error_code": str(mod_discipline_result.get("error_code", AntiBridgeGuard.SECURITY_ERR_MULTIPLAYER_MOD_POISONING)),
            "message": str(mod_discipline_result.get("message", "Multiplayer mode strictly forbids custom narrative paths and UI extension mods.")),
            "params": {}
        }

    var probe_guard_result: Dictionary = AntiBridgeGuard.validate_mode_transition(
        context.current_phase,
        WorldGatewayModel.GatewayPhase.MODE_SELECTED,
        context.selected_mode,
        target_mode,
        mode_report
    )
    if not bool(probe_guard_result.get("allowed", false)):
        return {
            "allowed": false,
            "error_code": str(probe_guard_result.get("error_code", "SECURITY_ERR_TRANSITION_BLOCKED")),
            "message": str(probe_guard_result.get("message", "Mode transition was blocked by security guard.")),
            "params": {}
        }

    return {"allowed": true}


## 将输入槽位数组统一归一化为严格校验的 SaveSlotStateDTO 列表
static func convert_account_slots(account_slots: Array) -> Dictionary:
    var converted: Array[SaveSlotStateDTO] = []
    var seen_slots: Dictionary = {}
    for raw_slot_entry in account_slots:
        var slot: SaveSlotStateDTO = null
        if raw_slot_entry is SaveSlotStateDTO:
            slot = raw_slot_entry
        elif raw_slot_entry is Dictionary:
            slot = SaveSlotStateDTO.from_dto(raw_slot_entry as Dictionary)
        else:
            return {"success": false, "error_code": "INVALID_ACCOUNT_SLOT_TYPE"}
        if slot.slot_id.is_empty() or seen_slots.has(slot.slot_id):
            return {"success": false, "error_code": "EMPTY_OR_DUPLICATE_ACCOUNT_SLOT"}
        seen_slots[slot.slot_id] = true
        converted.append(slot)
    return {"success": true, "slots": converted}


## 从候选槽位集合中匹配指定槽位（空 ID 回退首槽）
static func pick_target_slot(slots: Array, target_slot_id: String) -> SaveSlotStateDTO:
    if not target_slot_id.is_empty():
        for slot_entry in slots:
            if slot_entry is SaveSlotStateDTO and slot_entry.slot_id == target_slot_id:
                return slot_entry
        return null
    if slots.is_empty():
        return null
    return slots[0] as SaveSlotStateDTO


## 加载 GameConfig 中配置的世界目录映射表
static func load_worlds_catalog() -> Dictionary:
    var raw_worlds_catalog: Dictionary = GameConfig.get_dict("domains.world_gateway", "worlds_catalog", {})
    var worlds_catalog: Dictionary = {}
    for world_id in raw_worlds_catalog.keys():
        worlds_catalog[world_id] = WorldInstanceDTO.from_dto(raw_worlds_catalog[world_id], world_id)
    return worlds_catalog


## 拉取并同化外部虚空因果扰动至目标单机世界档案
static func assimilate_perturbations(effective_world_id: String) -> void:
    var perturbation_broker := CrossWorldPerturbationBroker.get_instance()
    if perturbation_broker == null:
        return
    var perturbations: Array[CrossWorldPerturbationDTO] = perturbation_broker.poll_perturbations_for_world(effective_world_id)
    if perturbations.is_empty():
        return
    var archive_repository := WorldArchiveRepository.get_instance()
    if archive_repository == null:
        return
    var world_instance: WorldInstance = archive_repository.load_world(effective_world_id)
    if world_instance == null:
        return

    for perturbation in perturbations:
        _append_single_perturbation_fragment(world_instance, perturbation)
        perturbation_broker.mark_world_visited(perturbation.perturbation_id, effective_world_id)
    archive_repository.save_world(world_instance)


## 当联机世界待决时将状态机推进至已选模式并等待界域清单校验
static func finalize_multiplayer_lobby_switch(
    context: WorldGatewayContextDTO,
    target_mode: int,
    selection_result: Dictionary
) -> Dictionary:
    if str(selection_result.get("error_code", "")) != "GATEWAY_ERR_MULTIPLAYER_PENDING":
        return selection_result
    context.selected_mode = target_mode
    context.current_phase = WorldGatewayModel.GatewayPhase.MODE_SELECTED
    context.selected_world_id = ""
    context.selected_slot_id = ""
    return {
        "success": true,
        "context": context.to_dto(),
        "mode": target_mode,
        "awaiting_realm_verification": true
    }


## 检查自定义模组列表是否包含非官方核心内容包
static func has_unofficial_custom_mod(custom_mods: Array) -> bool:
    for mod_entry in custom_mods:
        if not AntiBridgeGuard.is_vanilla_pack(mod_entry):
            return true
    return false


## 模式切换前复位世界会话、模式闸门与网关选档上下文
static func reset_gateway_selection_before_switch(context: WorldGatewayContextDTO) -> void:
    WorldSessionRuntimeService.deactivate_world_session()
    RuntimeModeGate.set_mode(RuntimeModeGate.Mode.SINGLE_PLAYER)
    context.selected_mode = WorldGatewayModel.GameMode.UNSELECTED
    context.selected_slot_id = ""
    context.selected_world_id = ""
    context.active_character_id = ""
    context.is_first_time_creation = false
    context.current_phase = WorldGatewayModel.GatewayPhase.GATEWAY_ENTERED


## 从静态目录条目与持久化世界仓储汇总可用世界档案摘要列表
static func collect_world_archive_entries(
    worlds_catalog: Dictionary,
    archive_repository: Variant
) -> Array[Dictionary]:
    var archive_entries: Array[Dictionary] = []
    var registered_world_ids: Dictionary = {}
    if archive_repository != null:
        if not archive_repository.is_loaded():
            archive_repository.load_all()
        var empty_summary: Dictionary = {}
        for archive_summary in archive_repository.list_worlds():
            var has_dto: bool = archive_summary != null and archive_summary.has_method("to_dto")
            var payload: Dictionary = archive_summary.to_dto() if has_dto else empty_summary
            var archive_world_id := String(payload.get("world_id", ""))
            if archive_world_id.is_empty():
                continue
            registered_world_ids[archive_world_id] = true
            archive_entries.append(payload)
    for world_id in worlds_catalog.keys():
        if registered_world_ids.has(world_id):
            continue
        var world_entry: Variant = worlds_catalog[world_id]
        var entry_has_dto: bool = world_entry != null and world_entry.has_method("to_dto")
        var entry_dto: Dictionary = world_entry.to_dto() if entry_has_dto else {"world_id": world_id}
        archive_entries.append(entry_dto)
    return archive_entries


## 向世界档案追加单条已同化的外部虚空扰动历史片段
static func _append_single_perturbation_fragment(
    world_instance: WorldInstance,
    perturbation: CrossWorldPerturbationDTO
) -> void:
    var fragment: Dictionary = {
        "event": "VOID_PERTURBATION_ASSIMILATED",
        "type": "VOID_PERTURBATION_ASSIMILATED",
        "perturbation_id": perturbation.perturbation_id,
        "origin_world_id": perturbation.origin_world_id,
        "resonance_intensity": perturbation.resonance_intensity,
        "timestamp_utc": int(Time.get_unix_time_from_system())
    }
    world_instance.append_history_fragment(fragment)


## 按选中世界 ID 从世界仓储加载 WorldInstance 注入上下文并同步世界历法
static func populate_world_instance_context(
    hud_context: Dictionary,
    selected_world_id: String,
    should_ensure_loaded: bool
) -> void:
    if selected_world_id.is_empty():
        return
    var world_repository := WorldArchiveRepository.get_instance()
    if world_repository == null:
        return
    if should_ensure_loaded and not world_repository.is_loaded():
        world_repository.load_all()
    var world_instance := world_repository.load_world(selected_world_id)
    if world_instance != null:
        hud_context["world_instance"] = world_instance
        if world_instance.world_time is Dictionary:
            var world_time_payload: Dictionary = world_instance.world_time as Dictionary
            hud_context["calendar_years"] = maxi(1, int(world_time_payload.get("year", 1)))
            hud_context["calendar_months"] = clampi(int(world_time_payload.get("month", 1)), 1, 12)
            hud_context["calendar_days"] = clampi(int(world_time_payload.get("day", 1)), 1, 30)
            hud_context["travel_hours"] = clampi(int(world_time_payload.get("tick", 0)) % 24, 0, 23)
