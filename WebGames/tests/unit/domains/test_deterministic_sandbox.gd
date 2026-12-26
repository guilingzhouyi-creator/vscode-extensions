# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_deterministic_sandbox.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：领域 5 确定性沙盒回放与因果守恒 (Deterministic Sandbox Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_deterministic_sandbox 测试契约
# ==============================================================================

## TestDeterministicDomain：单元测试：领域 5 确定性沙盒回放与因果守恒 (Deterministic Sandbox Tests)
class_name TestDeterministicDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results := []
	results.append(test_input_snapshot())
	results.append(test_deterministic_replay_hash_invariant())
	results.append(test_energy_conservation_assertion())
	results.append(test_authority_audit_defense())
	# 新增：RNG 高位派生原语
	results.append(test_rng_coin_no_alternation())
	results.append(test_rng_pick_no_short_cycle())
	results.append(test_rng_primitives_boundaries())

	var all_passed := true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	return { "domain": "Domain 05: 单机确定性回放校验器", "all_passed": all_passed, "results": results }

## 执行测试断言：test_input_snapshot
static func test_input_snapshot() -> Dictionary:
	var snapshot_bundle := DeterministicInputSnapshot.new()
	snapshot_bundle.tick = 42
	snapshot_bundle.action_command = "STAB"
	var text_sample = snapshot_bundle.serialize()
	var passed: Variant = (text_sample.tick == 42) and (text_sample.action_command == "STAB")
	return { "test": "TC-DET-01: 确定性输入快照构造", "passed": passed }

## 执行测试断言：test_deterministic_replay_hash_invariant
static func test_deterministic_replay_hash_invariant() -> Dictionary:
	var snaps: Array = []
	for slot_index in range(5):
		var local_entry := DeterministicInputSnapshot.new()
		local_entry.tick = slot_index
		local_entry.action_command = "SLASH" if slot_index % 2 == 0 else "STAB"
		local_entry.rng_seed = 1000 + slot_index
		snaps.append(local_entry)

	var run1 = DeterministicReplayEngine.simulate_replay(200.0, 5, snaps)
	var run2 = DeterministicReplayEngine.simulate_replay(200.0, 5, snaps)
	var passed: Variant = (run1.final_hash == run2.final_hash) and (run1.final_hp == run2.final_hp)
	return { "test": "TC-DET-02: 确定性沙盒回放 100% 相同哈希契约", "passed": passed, "hash": run1.final_hash }

## 执行测试断言：test_energy_conservation_assertion
static func test_energy_conservation_assertion() -> Dictionary:
	var is_passed = DeterministicReplayEngine.verify_energy_conservation(100.0, 70.0, 30.0)
	var bad = DeterministicReplayEngine.verify_energy_conservation(100.0, 70.0, 50.0)
	var passed: Variant = is_passed and not bad
	return { "test": "TC-DET-03: 系统能量守恒定律严格断言", "passed": passed }

## 执行测试断言：test_authority_audit_defense
static func test_authority_audit_defense() -> Dictionary:
	var fsm := AuthorityTriStateMachine.new()
	var normal = fsm.audit_input_continuity(10, 12, -2, 0)
	var desync = fsm.audit_input_continuity(10, 30, -2, 0)
	var cheat = fsm.audit_input_continuity(10, 10, -5, -8) # current_ap + cost = -13 < -10
	var passed: Variant = normal.valid and not desync.valid and not cheat.valid
	return { "test": "TC-DET-04: 时序攻击与透支作弊防御断言", "passed": passed }

## 执行测试断言：test_rng_coin_no_alternation
static func test_rng_coin_no_alternation() -> Dictionary:
	# 高位派生后 randi_range(0,1) 不再奇偶严格交替（避免低比特取模输出 0,1,0,1 可预测）
	var rng := DeterministicRNG.from_seed(20240917)
	var sequence: Array = []
	for slot_index in range(32):
		sequence.append(rng.randi_range(0, 1))
	var has_adjacent_same := false
	for next_slot_index in range(1, sequence.size()):
		if sequence[next_slot_index] == sequence[next_slot_index - 1]:
			has_adjacent_same = true
			break
	var has_zero := sequence.has(0)
	var has_one := sequence.has(1)
	var passed: Variant = has_adjacent_same and has_zero and has_one
	return { "test": "TC-DET-05: 掷硬币无奇偶交替（高位派生验证）", "passed": passed }

## 执行测试断言：test_rng_pick_no_short_cycle
static func test_rng_pick_no_short_cycle() -> Dictionary:
	# pick 偶数池下标不再固定短周期（防 size=4 时下标 2,3,0,1 循环）
	var rng := DeterministicRNG.from_seed(777)
	var pool := ["A", "B", "C", "D"]
	var idxs: Array = []
	for slot_index in range(32):
		idxs.append(pool.find(rng.pick(pool)))
	var has_all := idxs.has(0) and idxs.has(1) and idxs.has(2) and idxs.has(3)
	var cycle4 := true # 若存在严格 4 周期则视为回归
	for next_slot_index in range(4, idxs.size()):
		if idxs[next_slot_index] != idxs[next_slot_index - 4]:
			cycle4 = false
			break
	var passed: Variant = has_all and not cycle4
	return { "test": "TC-DET-06: pick 偶数池无短周期", "passed": passed }

## 执行测试断言：test_rng_primitives_boundaries
static func test_rng_primitives_boundaries() -> Dictionary:
	# 边界守卫回归：hi==lo / hi<lo / 空池 / 单元素 / 同种子可复现
	var rng := DeterministicRNG.from_seed(123)
	var local_entry = rng.randi_range(5, 5) == 5
	var inv = rng.randi_range(8, 3) == 8 # hi<lo → 守卫返 lo
	var empty = rng.pick([]) == null
	var single: Variant = rng.pick(["ONLY"]) # 显式 Variant：pick 返回 Variant，禁 := 推断（警告即错误）
	var same_seed_passed := true
	var first_operand := DeterministicRNG.from_seed(2024)
	var second_operand := DeterministicRNG.from_seed(2024)
	for slot_index in range(20):
		if first_operand.randf() != second_operand.randf():
			same_seed_passed = false
			break
	var passed: Variant = local_entry and inv and empty and single == "ONLY" and same_seed_passed
	return { "test": "TC-DET-07: RNG 原语边界守卫与同种子可复现回归", "passed": passed }
