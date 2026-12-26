# ==============================================================================
# 模块归属: 测试体系 (Tests · Frontend Unit & View Tests)
# 文件路径: res://tests/unit/frontend/test_fe_06_gacha_wish.gd
# 架构定位: Frontend System & View Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_fe_runner | 上游: frontend/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 前端第6卷: 抽卡祈愿系统白模测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_fe_06_gacha_wish 测试契约
# ==============================================================================

## TestFE06GachaWish：卡拉尔世界引擎 (Kalar World Engine) - 前端第6卷: 抽卡祈愿系统白模测试
class_name TestFE06GachaWish
extends RefCounted

const FeMountHelper = preload("res://tests/unit/frontend/fe_mount_test_helper.gd")

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "FE Vol 06: 抽卡祈愿系统（卡池/结果展示/保底记录）"

	results.append(_test_banner_switch())
	results.append(_test_ten_pull_reveal_flow())
	results.append(_test_pity_counter_accumulation())
	results.append(_test_mounted_real_gacha_wish())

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

static func _test_banner_switch() -> Dictionary:
	var view = GachaWishView.new()
	view.switch_banner("BANNER_STANDARD_WEAPON")
	var passed: Variant = (view.current_banner_id == "BANNER_STANDARD_WEAPON")
	view.free()
	return {
		"test": "TC-FE06-01: 祈愿限定/常驻卡池切换交互",
		"passed": passed
	}

static func _test_ten_pull_reveal_flow() -> Dictionary:
	var view = GachaWishView.new()
	var mock_items: Array = [
		{"item_id": "SWORD_SSR", "rarity": 5, "name": "烈焰裁决"},
		{"item_id": "BOW_SR", "rarity": 4, "name": "风行者之弓"}
	]
	var call_outcome = view.execute_pull_preview(10, mock_items)
	var passed: Variant = call_outcome.success and (view.anim_state == GachaWishView.WishAnimationState.RESULT_REVEAL) and (view.latest_pull_results.size() == 2)
	view.free()
	return {
		"test": "TC-FE06-02: 十连祈愿演出状态机与高光结果卡片呈现",
		"passed": passed
	}

static func _test_pity_counter_accumulation() -> Dictionary:
	var view = GachaWishView.new()
	view.current_pity_counter = 50
	view.execute_pull_preview(10, [])
	var passed: Variant = (view.current_pity_counter == 60)
	view.free()
	return {
		"test": "TC-FE06-03: 抽卡历史记录累加与保底进度步进",
		"passed": passed
	}

static func _test_mounted_real_gacha_wish() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var mount_handle := FeMountHelper.mount_scene("res://frontend/views/gacha_wish/gacha_wish_view.tscn", "real")
	var passed := bool(mount_handle.get("ok", false))
	var mounted_view: GachaWishView = mount_handle.get("view", null) as GachaWishView
	if mounted_view != null:
		mounted_view.switch_banner("BANNER_STANDARD_WEAPON")
		mounted_view._get_tabs().on_toggle_history_pressed()
		mounted_view._get_tabs().on_history_close_pressed()
		var pull_outcome := mounted_view.execute_pull_preview(1, [])
		passed = passed and mounted_view.is_mounted_in_tree() and mounted_view.get_child_count() > 0 and bool(pull_outcome.get("success", false)) and mounted_view.current_banner_id == "BANNER_STANDARD_WEAPON"
	FeMountHelper.unmount_scene(mount_handle)
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {
		"test": "TC-FE06-04: 真场景挂载 gacha_wish_view.tscn（real 模式卡池切换/历史弹窗与零残留）",
		"passed": passed and (orphan_after <= orphan_before)
	}
