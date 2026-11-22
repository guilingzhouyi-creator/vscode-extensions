# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_spatial_movement.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 31 复合空间坐标系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_spatial_movement 测试契约
# ==============================================================================

## TestSpatialMovementDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 31 复合空间坐标系统单元测试
class_name TestSpatialMovementDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 31: 复合空间坐标系与2D位移平滑演化引擎"

	results.append(_test_text_to_vector_translation())
	results.append(_test_speed_load_and_impedance_damping())
	results.append(_test_spatial_trigger_fsm_lifecycle())

	var passed_count := 0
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

static func _test_text_to_vector_translation() -> Dictionary:
	var location := SpatialLocationEntity.new("CONTINENT_CENTRAL", "TOWN_VALAN", "MAIN_STREET", Vector2(0, 0))

	# 向北走 10 米
	var entry_north = MovementVectorBridgeSolver.translate_text_step_to_vector("NORTH", 10.0)
	MovementVectorBridgeSolver.apply_displacement(location, entry_north)

	# 向东走 5 米
	var entry_east = MovementVectorBridgeSolver.translate_text_step_to_vector("EAST", 5.0)
	MovementVectorBridgeSolver.apply_displacement(location, entry_east)

	var passed: Variant = is_equal_approx(location.local_coordinates.x, 5.0) and is_equal_approx(location.local_coordinates.y, -10.0)
	return {
		"test": "TC-MOVE-01: 文字方位动词向连续欧氏向量位移精确映射",
		"passed": passed
	}

static func _test_speed_load_and_impedance_damping() -> Dictionary:
	# 基础 4.5m/s, AGI 10 (无修正), 负重 80kg (惩罚 0.5), 地形阻抗 2.0 (沼泽)
	var eff_speed = MovementVectorBridgeSolver.calculate_effective_speed(4.5, 10.0, 80.0, 2.0)
	# (4.5 * 1.0 * 0.5) / 2.0 = 1.125 m/s
	var passed: Variant = is_equal_approx(eff_speed, 1.125)
	return {
		"test": "TC-MOVE-02: 敏捷增益、负重惩罚与地质阻抗连续速度衰减",
		"passed": passed
	}

static func _test_spatial_trigger_fsm_lifecycle() -> Dictionary:
	var trigger := SpatialTriggerFSM.SpatialTriggerArea.new("TRIGGER_BOSS_ROOM", Vector2(100, 100), 10.0)

	# 外部 (0, 0)
	var initial_state = SpatialTriggerFSM.evaluate_trigger_state(trigger, Vector2(0, 0))
	# 步入边界 (105, 100) -> ENTERED
	var first_state = SpatialTriggerFSM.evaluate_trigger_state(trigger, Vector2(105, 100))
	# 内部停留 (100, 100) -> INSIDE
	var second_state = SpatialTriggerFSM.evaluate_trigger_state(trigger, Vector2(100, 100))
	# 移出外部 (150, 100) -> EXITED
	var third_state = SpatialTriggerFSM.evaluate_trigger_state(trigger, Vector2(150, 100))

	var passed: Variant = (initial_state == SpatialTriggerFSM.TriggerState.OUTSIDE) and (first_state == SpatialTriggerFSM.TriggerState.ENTERED) and (second_state == SpatialTriggerFSM.TriggerState.INSIDE) and (third_state == SpatialTriggerFSM.TriggerState.EXITED)
	return {
		"test": "TC-MOVE-03: 空间圆形与区域边界进出状态机完整生命周期",
		"passed": passed
	}
