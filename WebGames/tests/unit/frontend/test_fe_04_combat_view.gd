# ==============================================================================
# 模块归属: 测试体系 (Tests · Frontend Unit & View Tests)
# 文件路径: res://tests/unit/frontend/test_fe_04_combat_view.gd
# 架构定位: Frontend System & View Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_fe_runner | 上游: frontend/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 前端第4卷: 战斗界面系统白模测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_fe_04_combat_view 测试契约
# ==============================================================================

## TestFE04CombatView：卡拉尔世界引擎 (Kalar World Engine) - 前端第4卷: 战斗界面系统白模测试
class_name TestFE04CombatView
extends RefCounted

const FeMountHelper = preload("res://tests/unit/frontend/fe_mount_test_helper.gd")

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "FE Vol 04: 战斗界面系统（飘字/BOSS部位血条/战报回放/结算）"

	results.append(_test_floating_damage_text())
	results.append(_test_boss_segmented_hp_bar())
	results.append(_test_combat_settlement_overlay())
	results.append(_test_mounted_real_combat_view())

	var passed_count: int = 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

static func _test_floating_damage_text() -> Dictionary:
	var view = CombatView.new()
	var first_token = view.spawn_floating_damage(Vector2(100, 200), 1250.0, true, false)

	var passed: Variant = (view.floating_texts.size() == 1) and first_token.is_crit and is_equal_approx(first_token.amount, 1250.0)
	view.free()
	return {
		"test": "TC-FE04-01: 暴击伤害飘字实体生成与空间坐标投射",
		"passed": passed
	}

static func _test_boss_segmented_hp_bar() -> Dictionary:
	var view = CombatView.new()
	view.apply_snapshot({
		"boss_name": "远古灭世红龙",
		"boss_hp": 80000.0,
		"boss_max_hp": 100000.0,
		"boss_parts": [
			{"part_name": "左龙翼", "hp": 0, "max_hp": 10000, "is_broken": true},
			{"part_name": "龙心核", "hp": 50000, "max_hp": 50000, "is_broken": false}
		]
	})

	var passed: Variant = (view.boss_parts.size() == 2) and view.boss_parts[0].is_broken and (view.boss_name == "远古灭世红龙")
	view.free()
	return {
		"test": "TC-FE04-02: 巨型首领多部位结构血条与破损状态装载",
		"passed": passed
	}

static func _test_combat_settlement_overlay() -> Dictionary:
	var view = CombatView.new()
	view.apply_snapshot({"settlement": {"victory": true, "gold": 500, "items": ["SWORD_LEGEND", "DRAGON_SCALE"], "mvp": "亚瑟王"}})

	var passed: Variant = view.is_victory and (view.reward_gold == 500) and (view.mvp_player_name == "亚瑟王")
	view.free()
	return {
		"test": "TC-FE04-03: 讨伐结算面板胜利状态与战利品MVP呈现",
		"passed": passed
	}

static func _test_mounted_real_combat_view() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var mount_handle := FeMountHelper.mount_scene("res://frontend/views/combat_view/combat_view.tscn", "real")
	var passed := bool(mount_handle.get("ok", false))
	var mounted_view: CombatView = mount_handle.get("view", null) as CombatView
	if mounted_view != null:
		mounted_view._on_skill_pressed(1)
		passed = passed and mounted_view.is_mounted_in_tree() and mounted_view.get_child_count() > 0 and mounted_view.floating_texts.size() >= 1
	FeMountHelper.unmount_scene(mount_handle)
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {
		"test": "TC-FE04-04: 真场景挂载 combat_view.tscn（real 模式技能施放/权威飘字与零残留）",
		"passed": passed and (orphan_after <= orphan_before)
	}
