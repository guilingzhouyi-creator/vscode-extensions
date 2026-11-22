# ==============================================================================
# 模块归属: 测试与工程化工具层 (Dev Harness · 快照测试工程模式)
# 文件路径: res://dev_harness/snapshot_mode/snapshot_injection_solver.gd
# 架构定位: State Injection Engine / Multi-Anchor Injector
# 依赖与触发: 触发方: 测试用例 / 开发者控制台 | 下游: DAL, Lifecycle, WorldState, Bootstrap
# 职责说明: 提供测试快照全域状态装配注入与生命周期多锚点插桩流转，并在测试完成后执行对称清理。
# 退出语义与设计依据: 返回 { success, error_code, ... } | 设计依据: 快照注入与对称释放契约
# ==============================================================================
## SnapshotInjectionSolver：测试快照状态装配注入与对称重置引擎
class_name SnapshotInjectionSolver
extends RefCounted

const STAGE_INDEX_HUD_SYNC: int = 6
const STAGE_INDEX_FULL_EXIT: int = 10

static var _active_context: SessionFlowContextDTO = null
static var _active_wallet: CharacterWalletEntity = null
static var _active_physiology: CharacterPhysiologySheet = null
static var _injected_account_id: String = ""
static var _injected_mod_adaptation: Dictionary = {}

## 获取当前已注入的会话流上下文 DTO
static func get_active_context() -> SessionFlowContextDTO:
    return _active_context

## 获取当前已注入的角色钱包实体
static func get_active_wallet() -> CharacterWalletEntity:
    return _active_wallet

## 获取当前已注入的角色生理属性表
static func get_active_physiology() -> CharacterPhysiologySheet:
    return _active_physiology

## 获取当前快照注入生成的测试账号 ID
static func get_injected_account_id() -> String:
    return _injected_account_id

## 获取当前快照适配后的虚拟命途 MOD 结果字典
static func get_injected_mod_adaptation() -> Dictionary:
    return _injected_mod_adaptation

## 全域注入与状态装载入口（支持传入 TestSnapshotBundleDTO 或 Dictionary）
static func inject_and_hydrate(snapshot: Variant, target_stage_key: String = "") -> Dictionary:
    # 1. 环境安全守卫判定（生产构建绝对熔断）
    var environment_check := SnapshotEnvironmentGuard.validate_injection_environment()
    if not bool(environment_check.get("permitted", false)):
        return {
            "success": false,
            "error_code": environment_check.get("error_code", "ERR_TEST_MODE_DISABLED"),
            "message": environment_check.get("message", "Test mode disabled in production.")
        }

    var bundle: TestSnapshotBundleDTO = _normalize_snapshot_bundle(snapshot)
    if bundle == null:
        return {
            "success": false,
            "error_code": "ERR_NULL_SNAPSHOT",
            "message": SystemBaseMessages.MSG_NULL_REQUEST
        }

    GameBootstrap.assemble()
    _hydrate_virtual_destiny_mods(snapshot, bundle)

    # 3. 账号实体组装并注册至 AccountRepository 仓储索引
    if not _injected_account_id.is_empty():
        AccountRepository.get_instance().delete_account(_injected_account_id)
        _injected_account_id = ""
    _injected_account_id = _hydrate_account_to_repository(bundle)

    # 4. 构造生理实体与钱包实体
    var physiology := _build_physiology_sheet(bundle)
    var wallet := _build_wallet_entity(bundle)

    # 5. 通过 SaveDataAccessLayer 进行全域数据反装配灌溉
    var save_payload := _build_save_payload(bundle, wallet)
    var dal_outcome := SaveDataAccessLayer.apply_save_data(save_payload)
    var restored_domains: Array = dal_outcome.get("restored", {}).keys()

    # 6. 会话上下文 SessionFlowContextDTO 池化获取与全量注入
    var flow_context := _acquire_and_populate_context(bundle)

    # 7. 生命周期状态机跃迁推进至 RUNNING 态
    GameLifecycleManager.reset_for_test()
    var fsm: GameLifecycleManager = GameLifecycleManager.get_instance()
    fsm.transition_to(GameLifecycleModel.LifecyclePhase.BOOT_INITIALIZING)
    fsm.transition_to(GameLifecycleModel.LifecyclePhase.RUNNING)

    # 8. 主界面 HUD 快照同步汇聚
    var auth_hud_snapshot := AuthoritativeHudSyncService.trigger_initial_sync({
        "account_id": flow_context.account_id,
        "character_id": flow_context.character_id,
        "character_name": flow_context.character_name,
        "race_id": bundle.race_id,
        "physiology": physiology,
        "wallet": wallet,
        "current_location_id": bundle.location_name
    })
    var hud_snapshot := auth_hud_snapshot
    flow_context.hud_snapshot = hud_snapshot.to_dto() if hud_snapshot != null else {}
    flow_context.physiology_snapshot = bundle.physiology_data.duplicate(true)
    flow_context.wallet_snapshot = bundle.wallet_data.duplicate(true)
    _active_context = flow_context
    _active_wallet = wallet
    _active_physiology = physiology

    # 9. 目标阶段定位与桩位标记
    var effective_stage := target_stage_key if not target_stage_key.is_empty() else bundle.target_stage_key
    flow_context.stage_results["INJECTED_SNAPSHOT"] = {
        "snapshot_id": bundle.snapshot_id,
        "target_stage_key": effective_stage,
        "timestamp_utc": int(Time.get_unix_time_from_system())
    }
    flow_context.current_stage_index = _resolve_stage_index(effective_stage)

    return {
        "success": true,
        "error_code": "OK",
        "session_context": flow_context,
        "hud_snapshot": hud_snapshot,
        "target_stage_key": effective_stage,
        "hydrated_domains": restored_domains,
        "physiology_sheet": physiology,
        "wallet_entity": wallet,
        "snapshot_id": bundle.snapshot_id,
        "injected_account_id": _injected_account_id,
        "mod_adaptation": _injected_mod_adaptation
    }

## 测试结束后的对称清理与状态复位
static func teardown_snapshot(flow_context: SessionFlowContextDTO = null) -> void:
    if not _injected_account_id.is_empty():
        AccountRepository.get_instance().delete_account(_injected_account_id)
        _injected_account_id = ""
    AccountRepository.reset_for_tests()
    _active_context = null
    _active_wallet = null
    _active_physiology = null
    _injected_mod_adaptation.clear()
    AuthService.clear_sessions()
    if flow_context != null:
        SessionFlowContextDTO.release(flow_context)
    GameLifecycleManager.reset_for_test()
    SaveDataAccessLayer.reset_for_tests()
    RuntimeModeGate.reset_for_tests()
    SnapshotEnvironmentGuard.reset_for_test()

## 将入参归一化为 TestSnapshotBundleDTO
static func _normalize_snapshot_bundle(snapshot: Variant) -> TestSnapshotBundleDTO:
    if snapshot == null:
        return null
    if snapshot is TestSnapshotBundleDTO:
        return snapshot as TestSnapshotBundleDTO
    if snapshot is Dictionary:
        return TestSnapshotBundleDTO.from_dict(snapshot as Dictionary) as TestSnapshotBundleDTO
    return null

## 解析并装载内存虚拟命途 MOD 清单
static func _hydrate_virtual_destiny_mods(raw_snapshot: Variant, bundle: TestSnapshotBundleDTO) -> void:
    _injected_mod_adaptation.clear()
    var virtual_mods: Array = []
    var enabled_mod_ids: Array = ["*"]
    var has_virtual_mods: bool = false

    if raw_snapshot is Dictionary:
        var snapshot_map: Dictionary = raw_snapshot as Dictionary
        if snapshot_map.has("virtual_destiny_mods") and snapshot_map["virtual_destiny_mods"] is Array:
            virtual_mods = snapshot_map["virtual_destiny_mods"] as Array
            has_virtual_mods = true
        if snapshot_map.has("enabled_mod_ids") and snapshot_map["enabled_mod_ids"] is Array:
            enabled_mod_ids = snapshot_map["enabled_mod_ids"] as Array

    if not has_virtual_mods and bundle.domain_extensions.has("virtual_destiny_mods"):
        var extension_mods: Variant = bundle.domain_extensions.get("virtual_destiny_mods", [])
        if extension_mods is Array:
            virtual_mods = extension_mods as Array
            has_virtual_mods = true
        var extension_enabled: Variant = bundle.domain_extensions.get("enabled_mod_ids", ["*"])
        if extension_enabled is Array:
            enabled_mod_ids = extension_enabled as Array

    if not has_virtual_mods:
        return

    var adaptation_result: Dictionary = ModPrecheckAndAdaptationSolver.precheck_and_adapt_mod_list(virtual_mods, enabled_mod_ids)
    _injected_mod_adaptation = adaptation_result.duplicate(true)

## 构造生理实体
static func _build_physiology_sheet(snapshot: TestSnapshotBundleDTO) -> CharacterPhysiologySheet:
    var physiology := CharacterPhysiologySheet.new()
    physiology.race_id = snapshot.race_id
    var raw_attributes: Variant = snapshot.attributes
    if raw_attributes is Dictionary:
        for attribute_key in (raw_attributes as Dictionary).keys():
            physiology.attribute_levels[String(attribute_key).to_upper()] = int(raw_attributes[attribute_key])
    return physiology

## 构造钱包实体
static func _build_wallet_entity(snapshot: TestSnapshotBundleDTO) -> CharacterWalletEntity:
    var wallet := CharacterWalletEntity.new()
    wallet.copper = int(snapshot.wallet_data.get("copper", 0))
    wallet.silver = int(snapshot.wallet_data.get("silver", 0))
    wallet.gold = int(snapshot.wallet_data.get("gold", 1000))
    wallet.platinum = int(snapshot.wallet_data.get("platinum", 0))
    wallet.mana_monocrystals = int(snapshot.wallet_data.get("mana_monocrystals", 10))
    return wallet

## 构造存档反装配载荷
static func _build_save_payload(snapshot: TestSnapshotBundleDTO, wallet: CharacterWalletEntity) -> Dictionary:
    var save_payload := {
        "account": {
            "account_id": snapshot.account_id,
            "username": snapshot.username,
            "active_world_slot": snapshot.world_id,
            "active_slot_id": snapshot.slot_id
        },
        "character_creation": {
            "character_id": snapshot.character_id,
            "character_name": snapshot.character_name,
            "selected_race_id": snapshot.race_id,
            "selected_gender": snapshot.gender,
            "level": snapshot.level,
            "attributes": snapshot.attributes
        },
        "currency_economy": {
            "copper": wallet.copper,
            "silver": wallet.silver,
            "gold": wallet.gold,
            "platinum": wallet.platinum,
            "mana_monocrystals": wallet.mana_monocrystals
        },
        "lifecycle_physiology": {
            "race_id": snapshot.race_id,
            "current_hp": snapshot.physiology_data.get("current_hp", 100),
            "max_hp": snapshot.physiology_data.get("max_hp", 100),
            "current_mp": snapshot.physiology_data.get("current_mp", 50),
            "max_mp": snapshot.physiology_data.get("max_mp", 50),
            "stamina": snapshot.physiology_data.get("stamina", 100),
            "sanity": snapshot.physiology_data.get("sanity", 100),
            "hunger": snapshot.physiology_data.get("hunger", 0),
            "thirst": snapshot.physiology_data.get("thirst", 0),
            "attribute_levels": snapshot.attributes
        },
        "inventory": {
            "items": snapshot.inventory_items
        },
        "world_navigation": {
            "current_location_id": snapshot.location_name,
            "current_location_name": snapshot.location_name,
            "coordinates_x": snapshot.coordinates_x,
            "coordinates_y": snapshot.coordinates_y
        },
        "quest_causality": snapshot.quest_dag_state
    }
    for extension_key in snapshot.domain_extensions.keys():
        save_payload[extension_key] = snapshot.domain_extensions[extension_key]
    return save_payload

## 获取并填充会话上下文
static func _acquire_and_populate_context(snapshot: TestSnapshotBundleDTO) -> SessionFlowContextDTO:
    var flow_context := SessionFlowContextDTO.acquire()
    flow_context.account_id = snapshot.account_id if not snapshot.account_id.is_empty() else "ACC_DEV_INJECTED"
    flow_context.session_token = snapshot.session_token if not snapshot.session_token.is_empty() else "TOK_DEV_INJECTED"
    flow_context.username = snapshot.username if not snapshot.username.is_empty() else "DevAdventurer"
    flow_context.current_slot_id = snapshot.slot_id if not snapshot.slot_id.is_empty() else "SLOT_01"
    flow_context.character_id = snapshot.character_id if not snapshot.character_id.is_empty() else "CHAR_DEV_INJECTED"
    flow_context.character_name = snapshot.character_name if not snapshot.character_name.is_empty() else "InjectedHero"
    flow_context.race_id = snapshot.race_id
    flow_context.gender = snapshot.gender
    flow_context.current_world_id = snapshot.world_id
    return flow_context

## 将快照账号实体装配注入 AccountRepository 仓储索引
static func _hydrate_account_to_repository(snapshot: TestSnapshotBundleDTO) -> String:
    if snapshot.account_id.is_empty() and snapshot.username.is_empty():
        return ""
    var account_profile := AccountProfile.new()
    account_profile.account_id = snapshot.account_id if not snapshot.account_id.is_empty() else "ACC_DEV_INJECTED"
    account_profile.username = snapshot.username if not snapshot.username.is_empty() else "DevAdventurer"
    account_profile.active_slot_id = snapshot.slot_id if not snapshot.slot_id.is_empty() else "SLOT_01"
    var target_world: String = snapshot.world_id if not snapshot.world_id.is_empty() else "WORLD_DEFAULT_SP_01"
    account_profile.world_state_ref = target_world
    account_profile.bind_world_slot(target_world, account_profile.active_slot_id)
    var now_timestamp: int = int(Time.get_unix_time_from_system())
    account_profile.created_timestamp_utc = now_timestamp
    account_profile.last_login_timestamp_utc = now_timestamp
    AccountRepository.get_instance().save_account(account_profile)
    return account_profile.account_id

## 解析阶段键名对应的阶段序号
static func _resolve_stage_index(stage_key: String) -> int:
    match stage_key:
        "STAGE_01_REGISTER", "STAGE_01", "REGISTER": return 1
        "STAGE_02_INIT_SLOT", "STAGE_02", "INIT_SLOT": return 2
        "STAGE_03_SELECT_WORLD", "STAGE_03", "SELECT_WORLD": return 3
        "STAGE_04_CREATE_CHAR", "STAGE_04", "CREATE_CHAR": return 4
        "STAGE_05_PROLOGUE", "STAGE_05", "PROLOGUE": return 5
        "STAGE_06_HUD_SYNC", "STAGE_06", "HUD_SYNC": return 6
        "STAGE_07_ESC_MENU", "STAGE_07", "ESC_MENU": return 7
        "STAGE_08_EXIT_REQUEST", "STAGE_08", "EXIT_REQUEST": return 8
        "STAGE_09_SAVE_FLUSH", "STAGE_09", "SAVE_FLUSH": return 9
        "STAGE_10_FULL_EXIT", "STAGE_10", "FULL_EXIT": return STAGE_INDEX_FULL_EXIT
        _: return STAGE_INDEX_HUD_SYNC # 默认进入主界面 HUD 阶段
