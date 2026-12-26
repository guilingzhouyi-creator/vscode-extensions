# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_game_loop_fsm_pipeline.gd
# 架构定位: End-to-End Integration Test Pipeline
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 单元测试：游戏主循环与状态栈 (GameLoopFSM Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_game_loop_fsm_pipeline 测试契约
# ==============================================================================

## TestGameLoopFSMPipeline：单元测试：游戏主循环与状态栈 (GameLoopFSM Tests)
class_name TestGameLoopFSMPipeline extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array = []
	results.append(test_push_pop_single_active())
	results.append(test_switch_to_clears_stack())
	results.append(test_pop_guard_at_depth_one())
	results.append(test_context_merge_and_serialize())
	# 新增：同状态幂等压栈
	results.append(test_same_state_push_idempotent())
	var all_passed: bool = true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	return {"domain": "游戏主循环状态栈", "all_passed": all_passed, "results": results}

## 执行测试断言：test_push_pop_single_active
static func test_push_pop_single_active() -> Dictionary:
	var stack := GameLoopFSM.new()
	stack.push_state(GameLoopFSM.EngineState.LOGIN_AUTH)
	stack.push_state(GameLoopFSM.EngineState.WORLD_EXPLORATION)
	var passed: bool = stack.current_state == GameLoopFSM.EngineState.WORLD_EXPLORATION and stack.stack_depth() == 3
	stack.pop_state()
	passed = passed and stack.current_state == GameLoopFSM.EngineState.LOGIN_AUTH
	return {"test": "TC-FSM-01: 压栈/弹栈单活与深度", "passed": passed}

## 执行测试断言：test_switch_to_clears_stack
static func test_switch_to_clears_stack() -> Dictionary:
	var stack := GameLoopFSM.new()
	stack.push_state(GameLoopFSM.EngineState.WORLD_EXPLORATION, {"map": "town"})
	stack.switch_to(GameLoopFSM.EngineState.COMBAT_ENCOUNTER, {"enemy": "orc"})
	var passed: bool = stack.stack_depth() == 1 and stack.current_state == GameLoopFSM.EngineState.COMBAT_ENCOUNTER and stack.global_context.get("enemy") == "orc"
	return {"test": "TC-FSM-02: switch_to 清栈与上下文", "passed": passed}

## 执行测试断言：test_pop_guard_at_depth_one
static func test_pop_guard_at_depth_one() -> Dictionary:
	var stack := GameLoopFSM.new()
	var before: int = stack.stack_depth()
	var after: int = stack.pop_state()
	var passed: bool = before == 1 and stack.stack_depth() == 1 and after == GameLoopFSM.EngineState.BOOT_INIT
	return {"test": "TC-FSM-03: 栈深1时 pop 拒绝", "passed": passed}

## 执行测试断言：test_context_merge_and_serialize
static func test_context_merge_and_serialize() -> Dictionary:
	var stack := GameLoopFSM.new()
	stack.push_state(GameLoopFSM.EngineState.CHARACTER_SELECT, {"slot": 1})
	var payload_map: Dictionary = stack.serialize()
	var restored := GameLoopFSM.new()
	restored.deserialize(payload_map)
	var passed: bool = restored.current_state == stack.current_state and restored.global_context.get("slot") == 1
	return {"test": "TC-FSM-04: 上下文合并与序列化", "passed": passed}

## 执行测试断言：test_same_state_push_idempotent
static func test_same_state_push_idempotent() -> Dictionary:
	# L7：同状态带 context 重复 push 只刷新上下文、不追加重复栈帧
	var stack := GameLoopFSM.new()
	stack.push_state(GameLoopFSM.EngineState.LOGIN_AUTH)
	stack.push_state(GameLoopFSM.EngineState.CHARACTER_SELECT)
	var depth_before := stack.stack_depth()
	stack.push_state(GameLoopFSM.EngineState.CHARACTER_SELECT, {"slot": 1})
	stack.push_state(GameLoopFSM.EngineState.CHARACTER_SELECT, {"slot": 2})
	var same_passed = stack.stack_depth() == depth_before and stack.global_context.get("slot") == 2
	# 不同状态仍正常压栈
	stack.push_state(GameLoopFSM.EngineState.WORLD_EXPLORATION)
	var grow_passed = stack.stack_depth() == depth_before + 1
	var passed: Variant = same_passed and grow_passed and stack.current_state == GameLoopFSM.EngineState.WORLD_EXPLORATION
	return {"test": "TC-FSM-05: 同状态幂等压栈（不追加重复栈帧、仅刷新上下文）", "passed": passed}
