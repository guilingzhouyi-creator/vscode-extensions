# ==============================================================================
# 模块归属: 业务领域层 (Domains · 角色创建集群 (Character Creation))
# 文件路径: res://backend/domains/character_creation/mod_precheck_and_adaptation_solver.gd
# 架构定位: Domain Logic Component / Precheck & List Adaptation Solver
# 依赖与触发: 上游: WorldGateway / Orchestrator / UI | 下游: DestinyModManifestDTO, GameConfig | 配置:
# config/domains/character_creation/core.json, config/domains/starter_loadout/core.json | 信号: 无
# 职责说明: 单机显性命途 MOD 合规预检与多包列表冲突适配引擎；执行单包数值预算与因果天平静态预检、多包互斥/同名ID/UI策略冲突裁决，以及基础池与多包清单式动态合并适配。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================
# 核心算法与架构不变量契约 (Architecture Invariants & Complexity Contracts):
# 1. Inv-DESTINY-PRECHECK-1 (单包数值与因果天平边界):
#    - 自定义身世单维属性修正必须处于 [-2, 3]，六维净代数和必须处于 [-2, 4]；
#    - 自定义身世与套件初始金币必须处于 [0, 1000]；
#    - 自定义正负因果天赋对必须满足 pos_cost > 0, neg_cost < 0 且 |pos_cost + neg_cost| <= 1；
#    - 自定义初始行囊单套物品总数必须 <= 10 且每项 canonical_id 非空。
# 2. Inv-DESTINY-CHECKLIST-2 (勾选启用隔离预检法则):
#    - 候选列表内所有 MOD 均生成静态预检条目 precheck_checklist；
#    - 仅当被玩家显式勾选启用 (或 "*" 全选) 的包存在违规时阻断返回 ERR_MOD_COMPLIANCE_FAILED，
#      未勾选的坏包仅标记不合规而不阻断其余合法勾选包运行。
# 3. Inv-DESTINY-CONFLICT-3 (多包零歧义冲突阻断):
#    - 启用包集合存在 incompatible_packs 双向互斥 -> 阻断返回 ERR_MOD_INCOMPATIBLE_CONFLICT；
#    - 启用包集合存在同名 origin_id / trait_id / kit_id -> 阻断返回 ERR_MOD_DUPLICATE_ID_CONFLICT；
#    - 启用包集合对同一 UI 控件同时声明 ALLOW_MANUAL 与 FORCE_RANDOM -> 阻断返回 ERR_MOD_UI_POLICY_CONFLICT。
# 4. Inv-DESTINY-ADAPT-4 (基础池与多包无损清单合并):
#    - 按列表顺序将 GameConfig 内置基础池与已启用合规包的自定义池无损拼接，
#      生成后端权威解算所需的 adapted_manifest 与前端视图消费的 creation_ui_snapshot。
# 5. 算法退化与空间复杂度边界:
#    - 单包与多包预检时间复杂度 O(P * (O + T + K))，采用预建哈希集合实现 O(1) 同名撞车判重，
#      循环体内严格遵守零瞬态堆分配契约 (ADV-PRF-002)。
# 6. 退出语义与返回信封契约 (Exit Semantics & Envelope Contract):
#    - precheck_and_adapt_mod_list 始终返回 {success, error_code, enabled_pack_ids, precheck_checklist,
#      conflicts, adapted_manifest, creation_ui_snapshot}，确保前端视图与网关状态机零空指针安全消费。
# ==============================================================================

## ModPrecheckAndAdaptationSolver：Domain Logic Component / Precheck & List Adaptation Solver
class_name ModPrecheckAndAdaptationSolver
extends RefCounted

# ==============================================================================
# 一、多包列表冲突检测与清单式合并适配 (Multi-Pack Conflict & Adaptation)
# - 输入: candidate_packs (候选包数组), enabled_pack_ids (勾选启用包 ID 列表，["*"] 代表全选)
# - 输出: {success, error_code, enabled_pack_ids, precheck_checklist, conflicts, adapted_manifest,
#          creation_ui_snapshot}
# - 裁决顺序: 单包合规核验 -> 勾选集合规阻断 -> 互斥冲突 -> 同名ID撞车 -> UI策略冲突 -> 清单合并
# ==============================================================================

## 对候选 MOD 列表执行全量预检、按勾选列表过滤、检测多包冲突并输出合并后的适配清单与 UI 快照
static func precheck_and_adapt_mod_list(
    candidate_packs: Array,
    enabled_pack_ids: Array = ["*"]
) -> Dictionary:
    var is_all_enabled: bool = enabled_pack_ids.has("*")
    var enabled_set: Dictionary = _build_enabled_lookup(enabled_pack_ids)
    var base_reference_manifest: Dictionary = _collect_base_reference_manifest(candidate_packs, is_all_enabled, enabled_set)

    var precheck_checklist: Array[Dictionary] = []
    var enabled_manifests: Array[DestinyModManifestDTO] = []
    var collected_enabled_pack_ids: Array[String] = []
    var has_non_compliant_enabled: bool = false

    var ordered_packs: Array = _order_candidate_packs(candidate_packs, enabled_pack_ids, is_all_enabled)
    for raw_pack in ordered_packs:
        var single_result: Dictionary = ModManifestValidator.precheck_single_mod(raw_pack, base_reference_manifest)
        var manifest_dto: DestinyModManifestDTO = single_result.get("manifest")
        var pack_id: String = manifest_dto.pack_id
        var is_enabled: bool = is_all_enabled or (not pack_id.is_empty() and enabled_set.has(pack_id))
        var is_compliant: bool = bool(single_result.get("valid", false))

        var check_item: Dictionary = _build_checklist_item(single_result, is_compliant, is_enabled)
        precheck_checklist.append(check_item)

        if is_enabled:
            if not is_compliant:
                has_non_compliant_enabled = true
            else:
                enabled_manifests.append(manifest_dto)
                collected_enabled_pack_ids.append(pack_id)

    if has_non_compliant_enabled:
        return _build_adaptation_failure("ERR_MOD_COMPLIANCE_FAILED", collected_enabled_pack_ids, precheck_checklist, [])

    if enabled_manifests.is_empty():
        return _build_adaptation_failure("ERR_NO_BASE_CONTENT_MOD", collected_enabled_pack_ids, precheck_checklist, [])

    var incompatible_conflicts: Array[Dictionary] = _detect_incompatible_conflicts(enabled_manifests, collected_enabled_pack_ids)
    if not incompatible_conflicts.is_empty():
        return _build_adaptation_failure("ERR_MOD_INCOMPATIBLE_CONFLICT", collected_enabled_pack_ids, precheck_checklist, incompatible_conflicts)

    var duplicate_conflicts: Array[Dictionary] = _detect_duplicate_id_conflicts(enabled_manifests)
    if not duplicate_conflicts.is_empty():
        return _build_adaptation_failure("ERR_MOD_DUPLICATE_ID_CONFLICT", collected_enabled_pack_ids, precheck_checklist, duplicate_conflicts)

    var ui_conflicts: Array[Dictionary] = _detect_ui_policy_conflicts(enabled_manifests)
    if not ui_conflicts.is_empty():
        return _build_adaptation_failure("ERR_MOD_UI_POLICY_CONFLICT", collected_enabled_pack_ids, precheck_checklist, ui_conflicts)

    var topology_conflicts: Array[Dictionary] = []
    var sorted_manifests: Array[DestinyModManifestDTO] = _topological_sort_manifests(enabled_manifests, topology_conflicts, not is_all_enabled)
    if not topology_conflicts.is_empty():
        return _build_adaptation_failure("ERR_MOD_INCOMPATIBLE_CONFLICT", collected_enabled_pack_ids, precheck_checklist, topology_conflicts)

    collected_enabled_pack_ids.clear()
    for sorted_manifest in sorted_manifests:
        collected_enabled_pack_ids.append(sorted_manifest.pack_id)

    if not _has_base_content_pack(enabled_manifests):
        return _build_adaptation_failure("ERR_NO_BASE_CONTENT_MOD", collected_enabled_pack_ids, precheck_checklist, [])

    var adapted_manifest: Dictionary = ModAdaptationManifestMerger.build_adapted_manifest(sorted_manifests, collected_enabled_pack_ids)
    var creation_ui_snapshot: Dictionary = CreationUiSnapshotBuilder.build_creation_ui_snapshot(
        adapted_manifest,
        precheck_checklist,
        collected_enabled_pack_ids
    )

    return {
        "success": true,
        "error_code": "",
        "enabled_pack_ids": collected_enabled_pack_ids,
        "precheck_checklist": precheck_checklist,
        "conflicts": [],
        "adapted_manifest": adapted_manifest,
        "creation_ui_snapshot": creation_ui_snapshot
    }

# ==============================================================================
# 三、多包冲突检测辅助方法 (CC <= 15, Depth <= 3)
# ==============================================================================

## 收集启用中的基础包与全改包引用，合并生成前置校验所需的特质/行囊/DAG 查找表
static func _collect_base_reference_manifest(
    candidate_packs: Array,
    is_all_enabled: bool,
    enabled_set: Dictionary
) -> Dictionary:
    var traits_map: Dictionary = {}
    var kits_map: Dictionary = {}
    var dag_map: Dictionary = {}
    for raw_pack in candidate_packs:
        var candidate_dto: DestinyModManifestDTO = _extract_manifest_dto_fast(raw_pack)
        if candidate_dto == null or candidate_dto.pack_id.is_empty():
            continue
        if not is_all_enabled and not enabled_set.has(candidate_dto.pack_id):
            continue
        if candidate_dto.pack_profile in ["OFFICIAL_BASE", "TOTAL_CONVERSION"]:
            _merge_base_references_into(candidate_dto, traits_map, kits_map, dag_map)
    return {
        "traits": traits_map,
        "custom_starter_kits": kits_map,
        "dag_graphs": dag_map
    }


## 从原始条目快速提取或反序列化 DestinyModManifestDTO，类型不符时返回空
static func _extract_manifest_dto_fast(raw_pack: Variant) -> DestinyModManifestDTO:
    if raw_pack is DestinyModManifestDTO:
        return raw_pack as DestinyModManifestDTO
    if raw_pack is Dictionary:
        return DestinyModManifestDTO.from_dto(raw_pack as Dictionary)
    return null


## 将单个基础包中的自定义特质、初始行囊与叙事图字典合并到公共参考表
static func _merge_base_references_into(
    candidate_dto: DestinyModManifestDTO,
    traits_map: Dictionary,
    kits_map: Dictionary,
    dag_map: Dictionary
) -> void:
    if not candidate_dto.custom_traits.is_empty():
        traits_map.merge(candidate_dto.custom_traits, true)
    if not candidate_dto.custom_starter_kits.is_empty():
        kits_map.merge(candidate_dto.custom_starter_kits, true)
    if not candidate_dto.dag_graphs.is_empty():
        dag_map.merge(candidate_dto.dag_graphs, true)


## 检查已启用清单集合中是否至少包含一个官方基础包或全改包
static func _has_base_content_pack(enabled_manifests: Array[DestinyModManifestDTO]) -> bool:
    for manifest_dto in enabled_manifests:
        if manifest_dto.pack_profile in ["OFFICIAL_BASE", "TOTAL_CONVERSION"]:
            return true
    return false


## 将已启用包 ID 数组归一化为去空白后的查找集合
static func _build_enabled_lookup(enabled_pack_ids: Array) -> Dictionary:
    var enabled_lookup: Dictionary = {}
    for raw_pack_id in enabled_pack_ids:
        var clean_id: String = str(raw_pack_id).strip_edges()
        if not clean_id.is_empty():
            enabled_lookup[clean_id] = true
    return enabled_lookup

## 构造单条 MOD 预检清单展示项并深拷贝错误列表
static func _build_checklist_item(
    single_result: Dictionary,
    is_compliant: bool,
    is_enabled: bool
) -> Dictionary:
    return {
        "pack_id": str(single_result.get("pack_id", "")),
        "pack_name": str(single_result.get("pack_name", "")),
        "is_compliant": is_compliant,
        "is_enabled": is_enabled,
        "error_code": str(single_result.get("error_code", "")),
        "errors": (single_result.get("errors", []) as Array).duplicate(true)
    }

## 构造统一的预检/适配失败返回结构
static func _build_adaptation_failure(
    error_code: String,
    enabled_ids: Array[String],
    checklist: Array[Dictionary],
    conflicts: Array[Dictionary]
) -> Dictionary:
    return {
        "success": false,
        "error_code": error_code,
        "enabled_pack_ids": enabled_ids,
        "precheck_checklist": checklist,
        "conflicts": conflicts,
        "adapted_manifest": {},
        "creation_ui_snapshot": {}
    }

## 遍历所有已启用 MOD，汇总互斥宣言与缺失前置依赖冲突
static func _detect_incompatible_conflicts(
    enabled_manifests: Array[DestinyModManifestDTO],
    enabled_ids: Array[String]
) -> Array[Dictionary]:
    var conflicts: Array[Dictionary] = []
    var active_lookup: Dictionary = _build_enabled_lookup(enabled_ids)
    for manifest_dto in enabled_manifests:
        _check_pack_incompatibilities(manifest_dto, active_lookup, conflicts)
    return conflicts

## 校验单个 MOD 清单的互斥声明列表与前置依赖完整性并追加冲突条目
static func _check_pack_incompatibilities(
    manifest_dto: DestinyModManifestDTO,
    active_lookup: Dictionary,
    conflicts: Array[Dictionary]
) -> void:
    # 1. 检查互斥声明列表中是否命中当前已启用 MOD
    for incompatible_id in manifest_dto.incompatible_packs:
        if active_lookup.has(incompatible_id):
            _append_i18n_conflict(
                conflicts,
                manifest_dto.pack_id,
                incompatible_id,
                "mod_validation.pack_incompatible",
                {"pack_id": manifest_dto.pack_id, "incompatible_id": incompatible_id}
            )
    # 2. 检查前置依赖包是否均已启用
    for dependency_id in manifest_dto.dependencies:
        if not active_lookup.has(dependency_id):
            _append_i18n_conflict(
                conflicts,
                manifest_dto.pack_id,
                dependency_id,
                "mod_validation.pack_missing_dep",
                {"pack_id": manifest_dto.pack_id, "dependency_id": dependency_id}
            )

## 按 i18n 键登记模组兼容性或依赖缺失冲突条目
static func _append_i18n_conflict(
    conflicts: Array[Dictionary],
    pack_id: String,
    related_pack_id: String,
    message_key: String,
    message_parameters: Dictionary
) -> void:
    _append_conflict(
        conflicts,
        BackendErrorCodes.ERR_MOD_INCOMPATIBLE_CONFLICT,
        pack_id,
        related_pack_id,
        GameConfig.resolve_i18n_text(message_key, message_parameters)
    )

## 向邻接表和入度表登记当前 MOD 对同批次前置包的依赖边
static func _ensure_adjacency_bucket(adjacency_map: Dictionary, dependency_id: String) -> Array:
    if not adjacency_map.has(dependency_id):
        var fresh_bucket: Array = []
        adjacency_map[dependency_id] = fresh_bucket
    return adjacency_map[dependency_id] as Array

## 将单条前置依赖关系写入邻接表与入度计数映射
static func _record_dependencies(manifest_dto: DestinyModManifestDTO, manifest_by_pack_id: Dictionary, adjacency_map: Dictionary, in_degree: Dictionary) -> void:
    for dependency_id in manifest_dto.dependencies:
        if manifest_by_pack_id.has(dependency_id):
            _ensure_adjacency_bucket(adjacency_map, dependency_id).append(manifest_dto.pack_id)
            in_degree[manifest_dto.pack_id] = in_degree[manifest_dto.pack_id] + 1

## 扣减下游 MOD 的依赖入度并在归零时直接压入就绪队列
static func _decrement_dependents(
    dependents: Array,
    in_degree: Dictionary,
    manifest_by_pack_id: Dictionary,
    queue: Array[DestinyModManifestDTO]
) -> bool:
    var has_unlocked: bool = false
    for dependent_pack_id in dependents:
        in_degree[dependent_pack_id] = in_degree[dependent_pack_id] - 1
        if in_degree[dependent_pack_id] == 0:
            queue.append(manifest_by_pack_id[dependent_pack_id])
            has_unlocked = true
    return has_unlocked

## 当存在显式勾选列表时按其声明顺序重排候选包，并将未登记包追加至尾部
static func _order_candidate_packs(
    candidate_packs: Array,
    enabled_pack_ids: Array,
    is_all_enabled: bool
) -> Array:
    if is_all_enabled or enabled_pack_ids.is_empty():
        return candidate_packs
    # 1. 按 pack_id 索引候选包并归集无法提取 ID 的条目
    var packs_by_id: Dictionary = {}
    var remaining_packs: Array = []
    for raw_pack in candidate_packs:
        var manifest_dto: DestinyModManifestDTO = _extract_manifest_dto_fast(raw_pack)
        if manifest_dto != null and not manifest_dto.pack_id.is_empty():
            packs_by_id[manifest_dto.pack_id] = raw_pack
        else:
            remaining_packs.append(raw_pack)
    # 2. 按启用序列先行放置，再补齐其余已索引及未索引条目
    var ordered_packs: Array = []
    var placed_ids: Dictionary = {}
    for raw_enabled_id in enabled_pack_ids:
        var clean_enabled_id := str(raw_enabled_id).strip_edges()
        if packs_by_id.has(clean_enabled_id) and not placed_ids.has(clean_enabled_id):
            ordered_packs.append(packs_by_id[clean_enabled_id])
            placed_ids[clean_enabled_id] = true
    for raw_pack in candidate_packs:
        var manifest_dto: DestinyModManifestDTO = _extract_manifest_dto_fast(raw_pack)
        if manifest_dto != null and not manifest_dto.pack_id.is_empty() and not placed_ids.has(manifest_dto.pack_id):
            ordered_packs.append(raw_pack)
    for extra_pack in remaining_packs:
        ordered_packs.append(extra_pack)
    return ordered_packs


## 按前置依赖关系执行 Kahn 拓扑排序，存在环路时登记冲突并回退原序
static func _topological_sort_manifests(
    manifests: Array[DestinyModManifestDTO],
    conflicts: Array[Dictionary],
    preserve_input_order: bool = false
) -> Array[DestinyModManifestDTO]:
    if manifests.size() <= 1:
        return manifests

    var in_degree: Dictionary = {}
    var adjacency_map: Dictionary = {}
    var manifest_by_pack_id: Dictionary = {}
    var input_order_map: Dictionary = {}

    # 1. 初始化各包节点索引与依赖图入度
    for manifest_index in range(manifests.size()):
        var manifest_dto: DestinyModManifestDTO = manifests[manifest_index]
        manifest_by_pack_id[manifest_dto.pack_id] = manifest_dto
        input_order_map[manifest_dto.pack_id] = manifest_index
        in_degree[manifest_dto.pack_id] = 0

    for manifest_dto in manifests:
        _record_dependencies(manifest_dto, manifest_by_pack_id, adjacency_map, in_degree)

    # 2. 收集零入度起点并按输入顺位或优先级排序
    var queue: Array[DestinyModManifestDTO] = []
    for pack_id in in_degree.keys():
        if in_degree[pack_id] == 0:
            queue.append(manifest_by_pack_id[pack_id])
    var comparator := Callable(ModPrecheckAndAdaptationSolver, "_compare_manifest_input_order").bind(input_order_map) if preserve_input_order else Callable(ModPrecheckAndAdaptationSolver, "_compare_manifest_priority")
    queue.sort_custom(comparator)

    # 3. 逐层弹出就绪节点并释放下游依赖入度
    var sorted_manifests_list: Array[DestinyModManifestDTO] = []
    var empty_dependents: Array = []
    while not queue.is_empty():
        var source_manifest: DestinyModManifestDTO = queue.pop_front()
        sorted_manifests_list.append(source_manifest)
        var dependents: Array = adjacency_map.get(source_manifest.pack_id, empty_dependents)
        if _decrement_dependents(dependents, in_degree, manifest_by_pack_id, queue):
            queue.sort_custom(comparator)

    # 4. 已输出数量不足总包数说明存在循环依赖
    if sorted_manifests_list.size() < manifests.size():
        _append_conflict(
            conflicts,
            BackendErrorCodes.ERR_MOD_INCOMPATIBLE_CONFLICT,
            manifests[0].pack_id,
            "",
            GameConfig.resolve_i18n_text("mod_validation.cycle_detected")
        )
        return manifests

    return sorted_manifests_list

## 拓扑队列比较器：按调用方原始启用顺位升序排列
static func _compare_manifest_input_order(left: DestinyModManifestDTO, right: DestinyModManifestDTO, input_order_map: Dictionary) -> bool:
    return int(input_order_map.get(left.pack_id, 999999)) < int(input_order_map.get(right.pack_id, 999999))

## 拓扑队列比较器：优先按 priority 降序，同优先级按 pack_id 字典序升序
static func _compare_manifest_priority(left: DestinyModManifestDTO, right: DestinyModManifestDTO) -> bool:
    if left.priority != right.priority:
        return left.priority > right.priority
    return left.pack_id < right.pack_id


## 跨已启用 MOD 检测出身、特质及初始行囊实体的同名 ID 撞车冲突
static func _detect_duplicate_id_conflicts(
    enabled_manifests: Array[DestinyModManifestDTO]
) -> Array[Dictionary]:
    var conflicts: Array[Dictionary] = []
    var seen_origins: Dictionary = {}
    var seen_traits: Dictionary = {}
    var seen_kits: Dictionary = {}

    for manifest_dto in enabled_manifests:
        _check_pack_duplicate_ids(manifest_dto, seen_origins, seen_traits, seen_kits, conflicts)

    return conflicts

## 提取单个 MOD 的自定义出身、特质与行囊 ID 并登记查重
static func _check_pack_duplicate_ids(
    manifest_dto: DestinyModManifestDTO,
    seen_origins: Dictionary,
    seen_traits: Dictionary,
    seen_kits: Dictionary,
    conflicts: Array[Dictionary]
) -> void:
    for origin_entry in manifest_dto.custom_origins:
        var origin_id: String = str(origin_entry.get("origin_id", "")).strip_edges()
        if not origin_id.is_empty():
            _record_or_conflict_id(origin_id, manifest_dto.pack_id, seen_origins, "origin_id", conflicts)

    for trait_id in manifest_dto.custom_traits.keys():
        var trait_key: String = str(trait_id).strip_edges()
        if not trait_key.is_empty():
            _record_or_conflict_id(trait_key, manifest_dto.pack_id, seen_traits, "trait_id", conflicts)

    for kit_id in manifest_dto.custom_starter_kits.keys():
        var kit_key: String = str(kit_id).strip_edges()
        if not kit_key.is_empty():
            _record_or_conflict_id(kit_key, manifest_dto.pack_id, seen_kits, "kit_id", conflicts)

## 登记实体 ID 的首次归属包，若与不同 MOD 重名则写入同名冲突列表
static func _record_or_conflict_id(
    entity_id: String,
    pack_id: String,
    seen_map: Dictionary,
    id_kind: String,
    conflicts: Array[Dictionary]
) -> void:
    # 同一实体 ID 在不同 MOD 间重复声明时记录冲突
    if seen_map.has(entity_id):
        var previous_pack_id: String = str(seen_map[entity_id])
        if previous_pack_id != pack_id:
            _append_conflict(
                conflicts,
                BackendErrorCodes.ERR_MOD_DUPLICATE_ID_CONFLICT,
                previous_pack_id,
                pack_id,
                GameConfig.resolve_i18n_text("mod_validation.duplicate_entity_id", {
                    "id_kind": id_kind,
                    "entity_id": entity_id,
                    "first_pack": previous_pack_id,
                    "second_pack": pack_id
                })
            )
    else:
        seen_map[entity_id] = pack_id

## 检测多包之间在出身或特质选择策略上的 ALLOW_MANUAL 与 FORCE_RANDOM 对立冲突
static func _detect_ui_policy_conflicts(
    enabled_manifests: Array[DestinyModManifestDTO]
) -> Array[Dictionary]:
    var conflicts: Array[Dictionary] = []
    var origin_manual_pack: String = ""
    var origin_random_pack: String = ""
    var trait_manual_pack: String = ""
    var trait_random_pack: String = ""

    # 1. 扫描各 MOD 对出身与特质选择模式的显式声明
    for manifest_dto in enabled_manifests:
        var origin_mode: String = str(manifest_dto.ui_capabilities.get("origin_selection_mode", "INHERIT")).strip_edges()
        if origin_mode == "ALLOW_MANUAL" and origin_manual_pack.is_empty():
            origin_manual_pack = manifest_dto.pack_id
        elif origin_mode == "FORCE_RANDOM" and origin_random_pack.is_empty():
            origin_random_pack = manifest_dto.pack_id

        var trait_mode: String = str(manifest_dto.ui_capabilities.get("trait_selection_mode", "INHERIT")).strip_edges()
        if trait_mode == "ALLOW_MANUAL" and trait_manual_pack.is_empty():
            trait_manual_pack = manifest_dto.pack_id
        elif trait_mode == "FORCE_RANDOM" and trait_random_pack.is_empty():
            trait_random_pack = manifest_dto.pack_id

    # 2. 若同一维度同时出现手动放开与强制随机则记录策略冲突
    if not origin_manual_pack.is_empty() and not origin_random_pack.is_empty():
        _append_conflict(
            conflicts,
            BackendErrorCodes.ERR_MOD_UI_POLICY_CONFLICT,
            origin_manual_pack,
            origin_random_pack,
            GameConfig.resolve_i18n_text("mod_validation.ui_policy_origin_conflict")
        )

    if not trait_manual_pack.is_empty() and not trait_random_pack.is_empty():
        _append_conflict(
            conflicts,
            BackendErrorCodes.ERR_MOD_UI_POLICY_CONFLICT,
            trait_manual_pack,
            trait_random_pack,
            GameConfig.resolve_i18n_text("mod_validation.ui_policy_trait_conflict")
        )

    return conflicts

## 按统一结构向冲突集合追加一条预检冲突记录
static func _append_conflict(
    conflicts: Array[Dictionary],
    code: String,
    first_pack_id: String,
    second_pack_id: String,
    message: String
) -> void:
    conflicts.append({
        "error_code": code,
        "pack_a": first_pack_id,
        "pack_b": second_pack_id,
        "message": message
    })
