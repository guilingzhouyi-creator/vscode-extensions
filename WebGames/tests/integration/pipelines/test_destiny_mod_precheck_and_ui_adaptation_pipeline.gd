# ==============================================================================
# 模块归属: 集成测试层 (Integration · 单机显性MOD预检与命途UI多包列表适配流水线)
# 文件路径: res://tests/integration/pipelines/test_destiny_mod_precheck_and_ui_adaptation_pipeline.gd
# 架构定位: Integration Test Suite / End-to-End Pipeline Harness 跨域依赖: 上游: TestRegistry | 下游:
# ModPrecheckAndAdaptationSolver, WorldGatewayFSM, WorldCharacterCreationOrchestrator,
# AccountEntryView, SnapshotInjectionSolver, PrologueDagRegistry, WorldModAffinityManager | 配置:
# config/domains/*.json | 信号: 无直接监听
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 端到端验证单机显性MOD合规预检拦截、多MOD列表协同合并、冲突检测阻断、前端AccountEntryView受控UI解锁与载荷构建、
# 后端受控权威创角与初始装备入包及序章路由与世界锁前置固化、以及SnapshotInjectionSolver虚拟MOD注入装配与对称清理。
# 退出语义与设计依据: 退出码: 返回全量断言结果 | 设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## TestDestinyModPrecheckAndUiAdaptationPipeline：端到端验证单机显性MOD合规预检拦截、多MOD列表协同合并、冲突检测阻断、
## 前端AccountEntryView受控UI解
class_name TestDestinyModPrecheckAndUiAdaptationPipeline
extends TestCase

const TEST_SANDBOX_DIR: String = "user://test_sandbox_dmp_pipeline/"
const TEST_WORLD_ID: String = "WORLD_DMP_TEST_01"
const TEST_ACCOUNT_ID: String = "ACC_DMP_TEST_01"

# ==============================================================================
# 一、测试套件总入口与沙箱环境生命周期
# ==============================================================================

## 执行全量流水线测试 (TC-DMP-01 ~ TC-DMP-06)
static func run_all_tests() -> Dictionary:
    var results: Array = []
    results.append(test_single_mod_compliance_precheck_and_interception())
    results.append(test_multi_mod_collaborative_list_merging())
    results.append(test_multi_mod_conflict_detection_and_blocking())
    results.append(test_frontend_snapshot_controlled_ui_unlock_and_lock())
    results.append(test_backend_authoritative_creation_and_world_lock_closed_loop())
    results.append(test_harness_virtual_mod_injection_and_teardown())

    var all_passed := true
    var passed_count := 0
    for case_outcome in results:
        if bool(case_outcome.get("passed", false)):
            passed_count += 1
        else:
            all_passed = false

    return {
        "domain": "Destiny MOD Precheck & UI Adaptation Pipeline",
        "all_passed": all_passed,
        "passed_count": passed_count,
        "total_count": results.size(),
        "results": results
    }

## 装配纯净隔离沙箱
static func _setup_environment() -> void:
    WorldArchiveRepository.reset_for_tests()
    AccountRepository.reset_for_tests()
    SaveDataAccessLayer.reset_for_tests()
    RuntimeModeGate.reset_for_tests()

    var world_repository := WorldArchiveRepository.get_instance()
    world_repository.set_custom_root_dir(TEST_SANDBOX_DIR + "worlds/")
    world_repository.set_custom_catalog_path(TEST_SANDBOX_DIR + "worlds/world_catalog.json")
    world_repository.load_all()
    world_repository.create_world(TEST_WORLD_ID, "命途多包测试界域")

    var account_repository := AccountRepository.get_instance()
    account_repository.set_custom_registry_path(TEST_SANDBOX_DIR + "accounts/account_registry.json")
    account_repository.load_all()

    var account_profile := AccountProfile.new()
    account_profile.account_id = TEST_ACCOUNT_ID
    account_profile.username = "DestinyModTester"
    account_repository.save_account(account_profile)

## 对称清理沙箱
static func _teardown_environment() -> void:
    var lock_manager := WorldModAffinityManager.new()
    var lock_path: String = lock_manager.get_lock_file_path(TEST_WORLD_ID)
    if not lock_path.is_empty() and FileAccess.file_exists(lock_path):
        DirAccess.remove_absolute(lock_path)
    var world_repository := WorldArchiveRepository.get_instance()
    if world_repository.has_world(TEST_WORLD_ID):
        world_repository.delete_world(TEST_WORLD_ID)
    WorldArchiveRepository.reset_for_tests()
    AccountRepository.reset_for_tests()
    SaveDataAccessLayer.reset_for_tests()
    RuntimeModeGate.reset_for_tests()

# ==============================================================================
# 二、测试夹具数据构造器
# ==============================================================================

## 构造合规命途扩展包 A（观星学徒 + 星眸洞察/夜盲症 + 秘银长剑套件 + 专属序章路由）
static func _make_compliant_mod_a() -> Dictionary:
    return {
        "pack_id": "mod_astro_scholar",
        "pack_name": "星象学者命途扩展包",
        "version": "1.0.0",
        "author": "AstroStudio",
        "priority": 100,
        "ui_capabilities": {
            "origin_selection_mode": "ALLOW_MANUAL",
            "trait_selection_mode": "ALLOW_MANUAL",
            "allow_attribute_reroll": true
        },
        "custom_origins": [
            {
                "origin_id": "ASTRO_SCHOLAR",
                "name": "观星学徒",
                "desc": "自幼在银月尖塔观测星轨的学者",
                "race": "HIGH_ELF",
                "birth_region": "SILVER_MOON_SPIRE",
                "weight": 35,
                "initial_gold": 120,
                "attribute_bonus": {"INT": 2, "SPR": 1, "STR": - 1},
                "starter_kit_id": "KIT_ASTRO_SCHOLAR",
                "prologue_dag_id": "DAG_PROLOGUE_ASTRO_01"
            }
        ],
        "custom_traits": {
            "STAR_VISION": {
                "name": "星眸洞察",
                "type": "POSITIVE",
                "cost": 3,
                "desc": "夜观星象提升感知与法术洞察"
            },
            "NIGHT_BLINDNESS": {
                "name": "幽暗眩光",
                "type": "NEGATIVE",
                "cost": - 3,
                "desc": "受星辉反噬在深渊暗处视野受限"
            }
        },
        "paired_presets": [
            {
                "positive": "STAR_VISION",
                "negative": "NIGHT_BLINDNESS",
                "weight": 40
            }
        ],
        "custom_starter_kits": {
            "KIT_ASTRO_SCHOLAR": {
                "initial_gold": 80,
                "display_weapon": "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD",
                "initial_items": [
                    {"canonical_id": "KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD", "count": 1},
                    {"canonical_id": "KALAR:CONSUM:ALCHEMY:POTION_MANA", "count": 2}
                ]
            }
        },
        "custom_routing_rules": [
            {
                "origin_id": "ASTRO_SCHOLAR",
                "target_dag_id": "DAG_PROLOGUE_ASTRO_01"
            }
        ],
        "dag_graphs": {
            "DAG_PROLOGUE_ASTRO_01": {
                "dag_id": "DAG_PROLOGUE_ASTRO_01",
                "entry_node_id": "NODE_ASTRO_START",
                "terminal_node_id": "NODE_ASTRO_END",
                "nodes": {
                    "NODE_ASTRO_START": {"node_type": "START_ENTRY", "narrative_key": "narrative.prologue.awakening"},
                    "NODE_ASTRO_END": {"node_type": "TERMINAL_EXIT", "narrative_key": "narrative.prologue.completed", "required_prerequisites": ["NODE_ASTRO_START"]}
                },
                "edges": [ {"from_node_id": "NODE_ASTRO_START", "to_node_id": "NODE_ASTRO_END"}]
            }
        }
    }

## 构造合规命途扩展包 B（符文锻造师 + 符文之心/魔力过载 + 铁剑套件）
static func _make_compliant_mod_b() -> Dictionary:
    return {
        "pack_id": "mod_rune_forger",
        "pack_name": "矮人符文匠师扩展包",
        "version": "1.1.0",
        "author": "ForgeGuild",
        "priority": 110,
        "ui_capabilities": {
            "origin_selection_mode": "INHERIT",
            "trait_selection_mode": "INHERIT",
            "allow_attribute_reroll": false
        },
        "custom_origins": [
            {
                "origin_id": "RUNE_FORGER",
                "name": "符文锻造师",
                "desc": "深炉堡垒的秘银铭文学徒",
                "race": "MOUNTAIN_DWARF",
                "birth_region": "IRON_FORGE_CITADEL",
                "weight": 30,
                "initial_gold": 150,
                "attribute_bonus": {"STR": 2, "CON": 2, "AGI": - 1},
                "starter_kit_id": "KIT_RUNE_FORGER",
                "prologue_dag_id": "DAG_PROLOGUE_RUNE_01"
            }
        ],
        "custom_traits": {
            "RUNIC_HEART": {
                "name": "符文熔炉之心",
                "type": "POSITIVE",
                "cost": 2,
                "desc": "体魄强健且抗热"
            },
            "MANA_OVERLOAD": {
                "name": "魔力淤塞",
                "type": "NEGATIVE",
                "cost": - 2,
                "desc": "体内魔力运转滞重"
            }
        },
        "paired_presets": [
            {
                "positive": "RUNIC_HEART",
                "negative": "MANA_OVERLOAD",
                "weight": 35
            }
        ],
        "custom_starter_kits": {
            "KIT_RUNE_FORGER": {
                "initial_gold": 60,
                "display_weapon": "KALAR:EQUIP:WEAPON_BLADE:IRON_SWORD",
                "initial_items": [
                    {"canonical_id": "KALAR:EQUIP:WEAPON_BLADE:IRON_SWORD", "count": 1}
                ]
            }
        },
        "dag_graphs": {
            "DAG_PROLOGUE_RUNE_01": {
                "dag_id": "DAG_PROLOGUE_RUNE_01",
                "entry_node_id": "NODE_RUNE_START",
                "terminal_node_id": "NODE_RUNE_END",
                "nodes": {
                    "NODE_RUNE_START": {"node_type": "START_ENTRY", "narrative_key": "narrative.prologue.awakening"},
                    "NODE_RUNE_END": {"node_type": "TERMINAL_EXIT", "narrative_key": "narrative.prologue.completed", "required_prerequisites": ["NODE_RUNE_START"]}
                },
                "edges": [ {"from_node_id": "NODE_RUNE_START", "to_node_id": "NODE_RUNE_END"}]
            }
        }
    }

# ==============================================================================
# 三、六大核心端到端测试用例实现 (TC-DMP-01 ~ TC-DMP-06)
# ==============================================================================

## TC-DMP-01: 单机显性 MOD 合规预检拦截（合规包通过 vs 超标属性与失衡天赋阻断）
static func test_single_mod_compliance_precheck_and_interception() -> Dictionary:
    var mod_passed: Dictionary = _make_compliant_mod_a()
    var outcome_passed: Dictionary = ModManifestValidator.precheck_single_mod(mod_passed)
    var passed_valid: bool = bool(outcome_passed.get("valid", false)) and str(outcome_passed.get("error_code", "")) == ""

    var mod_over_stat: Dictionary = _make_compliant_mod_a()
    mod_over_stat["pack_id"] = "mod_cheat_stats"
    mod_over_stat["custom_origins"] = [
        {
            "origin_id": "GOD_ EMPEROR",
            "name": "超模神皇",
            "attribute_bonus": {"STR": 5, "CON": 5, "INT": 5},
            "initial_gold": 100
        }
    ]
    var outcome_stat: Dictionary = ModManifestValidator.precheck_single_mod(mod_over_stat)
    var passed_stat_blocked: bool = (not bool(outcome_stat.get("valid", true))) \
        and str(outcome_stat.get("error_code", "")) == "ERR_DESTINY_STAT_BUDGET_EXCEEDED"

    var mod_imbalance_trait: Dictionary = _make_compliant_mod_a()
    mod_imbalance_trait["pack_id"] = "mod_cheat_trait"
    mod_imbalance_trait["custom_traits"] = {
        "CHEAT_BLESSING": {"name": "无代价神赐", "type": "POSITIVE", "cost": 5},
        "TINY_FLAW": {"name": "微瑕", "type": "NEGATIVE", "cost": - 1}
    }
    mod_imbalance_trait["paired_presets"] = [
        {"positive": "CHEAT_BLESSING", "negative": "TINY_FLAW", "weight": 50}
    ]
    var outcome_trait: Dictionary = ModManifestValidator.precheck_single_mod(mod_imbalance_trait)
    var passed_trait_blocked: bool = (not bool(outcome_trait.get("valid", true))) \
        and str(outcome_trait.get("error_code", "")) == "ERR_DESTINY_CAUSALITY_IMBALANCE"

    var gateway_fsm := WorldGatewayFSM.new(TEST_ACCOUNT_ID)
    gateway_fsm.context.selected_mode = WorldGatewayModel.GameMode.MULTIPLAYER
    var mp_reject: Dictionary = gateway_fsm.precheck_and_configure_single_player_mods([mod_passed])
    var passed_mana_rejected: bool = (not bool(mp_reject.get("success", true))) \
        and str(mp_reject.get("error_code", "")) == AntiBridgeGuard.SECURITY_ERR_MULTIPLAYER_MOD_POISONING

    var passed: bool = passed_valid and passed_stat_blocked and passed_trait_blocked and passed_mana_rejected
    return {
        "test": "TC-DMP-01: 单机显性 MOD 合规预检拦截",
        "passed": passed
    }

## TC-DMP-02: 多 MOD 列表清单式协同合并适配（Vanilla + MOD A + MOD B 全量保留）
static func test_multi_mod_collaborative_list_merging() -> Dictionary:
    var had_overlay := GameConfig.has_active_mod_overlay()
    var official_pkg: Dictionary = ModPackageDiscoverySolver.load_full_mod_package_from_dir("res://mods/official_kalar")
    var mod_first: Dictionary = _make_compliant_mod_a()
    var mod_second: Dictionary = _make_compliant_mod_b()

    var gateway_fsm := WorldGatewayFSM.new(TEST_ACCOUNT_ID)
    gateway_fsm.context.selected_mode = WorldGatewayModel.GameMode.SINGLE_PLAYER
    var call_outcome: Dictionary = gateway_fsm.precheck_and_configure_single_player_mods(
        [official_pkg, mod_first, mod_second],
        ["official_kalar", "mod_astro_scholar", "mod_rune_forger"]
    )
    var passed_success: bool = bool(call_outcome.get("success", false))

    var manifest: Dictionary = gateway_fsm.get_adapted_mod_manifest()
    var origins_category: Dictionary = manifest.get("origins_catalog", {})
    var has_vanilla_origin: bool = origins_category.has("IMPERIAL_NOBLE")
    var has_mod_first_origin: bool = origins_category.has("ASTRO_SCHOLAR")
    var has_mod_second_origin: bool = origins_category.has("RUNE_FORGER")

    var kits: Dictionary = manifest.get("custom_starter_kits", {})
    var has_both_kits: bool = kits.has("KIT_ASTRO_SCHOLAR") and kits.has("KIT_RUNE_FORGER")

    var interface_snapshot: Dictionary = gateway_fsm.get_creation_ui_snapshot()
    var ui_origins: Array = interface_snapshot.get("available_origins", [])
    var ui_traits: Array = interface_snapshot.get("available_trait_pairs", [])
    var passed_interface_lists: bool = ui_origins.size() >= 3 and ui_traits.size() >= 3

    gateway_fsm.exit_to_gateway()
    if not had_overlay:
        TestCase.unmount_mod_overlay_for_test()
    var passed: bool = passed_success and has_vanilla_origin and has_mod_first_origin and has_mod_second_origin and has_both_kits and passed_interface_lists
    return {
        "test": "TC-DMP-02: 多 MOD 列表清单式协同合并适配",
        "passed": passed
    }

## TC-DMP-03: 多 MOD 冲突检测阻断（同名 origin_id 冲突与 UI 策略互斥冲突）
static func test_multi_mod_conflict_detection_and_blocking() -> Dictionary:
    var mod_1: Dictionary = _make_compliant_mod_a()
    var mod_2: Dictionary = _make_compliant_mod_b()
    mod_2["custom_origins"] = [
        {
            "origin_id": "ASTRO_SCHOLAR",
            "name": "重名观星者",
            "race_id": "HUMAN",
            "attribute_bonus": {"INT": 1},
            "initial_gold": 50
        }
    ]

    var gateway_fsm := WorldGatewayFSM.new(TEST_ACCOUNT_ID)
    gateway_fsm.context.selected_mode = WorldGatewayModel.GameMode.SINGLE_PLAYER
    var dup_outcome: Dictionary = gateway_fsm.precheck_and_configure_single_player_mods([mod_1, mod_2])
    var passed_dup_blocked: bool = (not bool(dup_outcome.get("success", true))) \
        and str(dup_outcome.get("error_code", "")) == "ERR_MOD_DUPLICATE_ID_CONFLICT" \
        and not (dup_outcome.get("conflicts", []) as Array).is_empty()

    var mod_manual: Dictionary = _make_compliant_mod_a()
    var mod_force_random: Dictionary = _make_compliant_mod_b()
    mod_force_random["ui_capabilities"] = {
        "origin_selection_mode": "FORCE_RANDOM",
        "trait_selection_mode": "INHERIT",
        "allow_attribute_reroll": false
    }
    var policy_outcome: Dictionary = gateway_fsm.precheck_and_configure_single_player_mods([mod_manual, mod_force_random])
    var passed_policy_blocked: bool = (not bool(policy_outcome.get("success", true))) \
        and str(policy_outcome.get("error_code", "")) == "ERR_MOD_UI_POLICY_CONFLICT" \
        and gateway_fsm.get_adapted_mod_manifest().is_empty()

    var passed: bool = passed_dup_blocked and passed_policy_blocked
    return {
        "test": "TC-DMP-03: 多 MOD 冲突检测阻断",
        "passed": passed
    }

## TC-DMP-04: 前端 AccountEntryView 快照驱动受控 UI 解锁与锁定
static func test_frontend_snapshot_controlled_ui_unlock_and_lock() -> Dictionary:
    var view := AccountEntryView.new()
    view.form_character_name = "星轨行者"

    # 1. 原生默认状态：严禁自选身世、自选天赋与属性重随
    var locked_origin_passed: bool = not view.select_custom_origin("ASTRO_SCHOLAR")
    var locked_trait_passed: bool = not view.select_custom_trait("STAR_VISION")
    var locked_reroll_passed: bool = not view.trigger_mod_attribute_reroll()
    var locked_payload: Dictionary = view.build_creation_request_payload()
    var locked_extra_empty: bool = (locked_payload.get("extra_custom_fields", {}) as Dictionary).is_empty()

    # 2. 注入合规多MOD预检生成的 creation_ui_snapshot
    var official_pkg: Dictionary = ModPackageDiscoverySolver.load_full_mod_package_from_dir("res://mods/official_kalar")
    var adapt_outcome: Dictionary = ModPrecheckAndAdaptationSolver.precheck_and_adapt_mod_list([
        official_pkg,
        _make_compliant_mod_a(),
        _make_compliant_mod_b()
    ])
    var interface_snapshot: Dictionary = adapt_outcome.get("creation_ui_snapshot", {})
    view.apply_snapshot({"creation_ui_snapshot": interface_snapshot})

    var unlocked_origin_passed: bool = view.select_custom_origin("ASTRO_SCHOLAR")
    var unlocked_trait_passed: bool = view.select_custom_trait("STAR_VISION")
    var unlocked_reroll_passed: bool = view.trigger_mod_attribute_reroll()
    var invalid_origin_blocked: bool = not view.select_custom_origin("NON_EXISTENT_ORIGIN")

    var unlocked_payload: Dictionary = view.build_creation_request_payload()
    var extra: Dictionary = unlocked_payload.get("extra_custom_fields", {})
    var payload_fields_passed: bool = str(extra.get("selected_origin_id", "")) == "ASTRO_SCHOLAR" \
        and str(extra.get("selected_positive_trait", "")) == "STAR_VISION" \
        and int(extra.get("reroll_nonce", 0)) == 1

    view.free()

    var passed: bool = locked_origin_passed and locked_trait_passed and locked_reroll_passed and locked_extra_empty \
        and unlocked_origin_passed and unlocked_trait_passed and unlocked_reroll_passed and invalid_origin_blocked and payload_fields_passed
    return {
        "test": "TC-DMP-04: 前端 AccountEntryView 快照驱动受控 UI 解锁与锁定",
        "passed": passed
    }

## TC-DMP-05: 后端受控权威创角、专属初始装备入包、专属序章路由与 world_mod_lock.json 前置锁定完整流程
static func test_backend_authoritative_creation_and_world_lock_closed_loop() -> Dictionary:
    _setup_environment()
    var kalar_mount: Dictionary = TestCase.mount_official_kalar_for_test()
    var official_pkg: Dictionary = kalar_mount.get("package", {})

    var gateway_fsm := WorldGatewayFSM.new(TEST_ACCOUNT_ID)
    gateway_fsm.enter_gateway()
    var account_repository := AccountRepository.get_instance()
    var account_profile: AccountProfile = account_repository.find_by_id(TEST_ACCOUNT_ID)
    gateway_fsm.select_mode_for_account(WorldGatewayModel.GameMode.SINGLE_PLAYER, account_profile, {}, TEST_WORLD_ID, "SLOT_01")

    var precheck_outcome: Dictionary = gateway_fsm.precheck_and_configure_single_player_mods([
        official_pkg,
        _make_compliant_mod_a(),
        _make_compliant_mod_b()
    ])
    var passed_precheck: bool = bool(precheck_outcome.get("success", false))

    var request_envelope := AuthoritativeCharacterCreationRequestDTO.new()
    request_envelope.account_id = TEST_ACCOUNT_ID
    request_envelope.world_id = TEST_WORLD_ID
    request_envelope.slot_id = 1
    request_envelope.character_name = "阿斯特拉"
    request_envelope.request_seed = 70007
    request_envelope.extra_custom_fields = {
        "selected_origin_id": "ASTRO_SCHOLAR",
        "selected_positive_trait": "STAR_VISION",
        "reroll_nonce": 2
    }

    var create_outcome: Dictionary = WorldCharacterCreationOrchestrator.create_character_authoritative(request_envelope, gateway_fsm)
    var passed_created: bool = bool(create_outcome.get("success", false))
    var profile: CharacterProfile = create_outcome.get("profile", null)
    var passed_origin_and_trait: bool = profile != null \
        and str(profile.growth_state.get("origin_id", "")) == "ASTRO_SCHOLAR" \
        and str(profile.growth_state.get("race_id", "")) == "HIGH_ELF" \
        and (profile.growth_state.get("selected_traits", []) as Array).has("STAR_VISION")

    var pres: CharacterCreationPresentationDTO = create_outcome.get("presentation", null)
    var passed_equip: bool = pres != null and not pres.starter_equipment.is_empty()

    var dag: NarrativeDAGGraphDTO = PrologueDagRegistry.resolve_prologue_dag(
        "HIGH_ELF",
        "ASTRO_SCHOLAR",
        gateway_fsm.get_adapted_mod_manifest()
    )
    var passed_dag: bool = dag != null and dag.dag_id == "DAG_PROLOGUE_ASTRO_01"

    var lock_data: Dictionary = WorldModAffinityManager.new().load_world_mod_lock(TEST_WORLD_ID)
    var passed_lock: bool = bool(lock_data.get("exists", false)) \
        and (lock_data.get("locked_packs", []) as Array).size() == 3

    # 验证未启用自选时后端零信任剥离伪造自选字段
    TestCase.mount_official_kalar_for_test()
    var request_unauth := AuthoritativeCharacterCreationRequestDTO.new()
    request_unauth.account_id = TEST_ACCOUNT_ID
    request_unauth.world_id = TEST_WORLD_ID
    request_unauth.slot_id = 2
    request_unauth.character_name = "原生旅者"
    request_unauth.request_seed = 70008
    request_unauth.extra_custom_fields = {
        "selected_origin_id": "ASTRO_SCHOLAR",
        "selected_positive_trait": "STAR_VISION"
    }
    var unauth_outcome: Dictionary = WorldCharacterCreationOrchestrator.create_character_authoritative(request_unauth, null, {})
    var unauth_profile: CharacterProfile = unauth_outcome.get("profile", null)
    var passed_zero_trust: bool = unauth_profile != null \
        and str(unauth_profile.growth_state.get("origin_id", "")) != "ASTRO_SCHOLAR"

    TestCase.unmount_mod_overlay_for_test()
    _teardown_environment()

    var passed: bool = passed_precheck and passed_created and passed_origin_and_trait and passed_equip and passed_dag and passed_lock and passed_zero_trust
    return {
        "test": "TC-DMP-05: 后端受控权威创角、装备装配、序章路由与世界锁前置固化流程",
        "passed": passed
    }

## TC-DMP-06: 工程方 SnapshotInjectionSolver 内存虚拟 MOD 一键注入装配与 teardown 对称清理验证
static func test_harness_virtual_mod_injection_and_teardown() -> Dictionary:
    var official_pkg: Dictionary = ModPackageDiscoverySolver.load_full_mod_package_from_dir("res://mods/official_kalar")
    var snapshot_payload: Dictionary = {
        "snapshot_id": "SNAP_VIRTUAL_DESTINY_MODS_01",
        "account_id": "ACC_HARNESS_DMP_01",
        "username": "HarnessModTester",
        "character_id": "CHAR_HARNESS_DMP_01",
        "character_name": "HarnessAstro",
        "race_id": "HIGH_ELF",
        "world_id": "WORLD_DEFAULT_SP_01",
        "slot_id": "SLOT_01",
        "virtual_destiny_mods": [
            official_pkg,
            _make_compliant_mod_a(),
            _make_compliant_mod_b()
        ],
        "enabled_mod_ids": ["official_kalar", "mod_astro_scholar", "mod_rune_forger"]
    }

    var inject_outcome: Dictionary = SnapshotInjectionSolver.inject_and_hydrate(snapshot_payload)
    var passed_inject: bool = bool(inject_outcome.get("success", false))
    var mod_adapt: Dictionary = inject_outcome.get("mod_adaptation", {})
    var passed_adapted: bool = bool(mod_adapt.get("success", false)) \
        and not (mod_adapt.get("adapted_manifest", {}) as Dictionary).is_empty() \
        and not (mod_adapt.get("creation_ui_snapshot", {}) as Dictionary).is_empty() \
        and not SnapshotInjectionSolver.get_injected_mod_adaptation().is_empty()

    var session_context = inject_outcome.get("session_context", null)
    SnapshotInjectionSolver.teardown_snapshot(session_context)
    TestCase.unmount_mod_overlay_for_test()
    var passed_teardown_clean: bool = SnapshotInjectionSolver.get_injected_mod_adaptation().is_empty()

    var passed: bool = passed_inject and passed_adapted and passed_teardown_clean
    return {
        "test": "TC-DMP-06: 工程方 SnapshotInjectionSolver 内存虚拟 MOD 装配与对称清理",
        "passed": passed
    }
