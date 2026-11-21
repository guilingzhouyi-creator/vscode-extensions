# ==============================================================================
# 模块归属: 基础设施层 (Infrastructure · Lifecycle FSM)
# 文件路径: res://backend/infrastructure/game_loop_fsm.gd
# 架构定位: Deterministic Game Loop FSM
# 依赖与触发: 上游: GameBootstrap, WorldGateway | 下游: EventBusCore
#           配置: config/infrastructure/fsm.json | 信号: 主循环状态跃迁广播
# 职责说明: 顶层生命周期主循环状态机：冷启动 -> 登录 -> 创角 -> 大地图 -> 战斗 -> 结算
#           状态栈保证栈顶单活、幂等切换与全局上下文不丢失；场景切入切出 DTO 契约
#           全部经枚举强类型约束，不在代码内固定字符串状态字面量。
# 退出语义与设计依据: 全局游戏主循环状态机规范
# ==============================================================================

## GameLoopFSM：Deterministic Game Loop FSM
class_name GameLoopFSM extends RefCounted

# ==============================================================================
# 一、状态枚举与状态
# ==============================================================================

enum EngineState {
	BOOT_INIT, # 引擎冷启动与配置预热
	LOGIN_AUTH, # 鉴权登录与会话初始化
	CHARACTER_SELECT, # 创角与角色槽位选择
	WORLD_EXPLORATION, # 大地图探索与城镇漫游（文字版首版）
	COMBAT_ENCOUNTER, # 局部战术回合侵彻战斗
	SETTLEMENT_REWARD, # 战后结算与任务交付
	PAUSED_MODAL # 模态弹窗与暂停冻结
}

var state_stack: Array[EngineState] = []
var current_state: EngineState = EngineState.BOOT_INIT
var global_context: Dictionary = {}

# ==============================================================================
# 二、状态栈操作（压栈 / 弹栈 / 切换）
# ==============================================================================

## 构造：初始化状态栈（BOOT_INIT 单帧）与全局上下文
func _init() -> void:
	state_stack = [EngineState.BOOT_INIT]
	current_state = EngineState.BOOT_INIT
	global_context = {}

## 压栈：新状态入栈并合并上下文（幂等：重复压同状态仅刷新上下文，不追加重复栈帧）
func push_state(new_state: EngineState, context_payload: Dictionary = {}) -> void:
	if not context_payload.is_empty():
		global_context.merge(context_payload, true)
	if new_state == current_state:
		return
	state_stack.append(new_state)
	current_state = new_state
	EventBusCore.get_instance().emit_domain_event("engine.state_pushed", {"category_key": "lifecycle", "args": [new_state], "summary": {"state": new_state}})

## 弹栈：回到上一状态（栈深 1 时拒绝，保持单活）
func pop_state() -> EngineState:
	if state_stack.size() <= 1:
		return current_state
	state_stack.pop_back()
	current_state = state_stack.back()
	EventBusCore.get_instance().emit_domain_event("engine.state_popped", {"category_key": "lifecycle", "args": [current_state], "summary": {"state": current_state}})
	return current_state

## 切换：清空栈至目标状态（用于登录→选角等切段）
func switch_to(target: EngineState, context_payload: Dictionary = {}) -> void:
	state_stack = [target]
	current_state = target
	global_context = context_payload.duplicate() if not context_payload.is_empty() else {}
	EventBusCore.get_instance().emit_domain_event("engine.state_switched", {"category_key": "lifecycle", "args": [target], "summary": {"state": target}})

## 是否可弹栈（栈深 > 1 时保持栈顶单活）
func can_pop() -> bool:
	return state_stack.size() > 1

## 获取当前状态栈深度（最小返回 0）
func stack_depth() -> int:
	return maxi(0, state_stack.size())

# ==============================================================================
# 三、序列化与反序列化（存档持久化）
# ==============================================================================

## 状态栈序列化（栈帧/当前状态/全局上下文）
func serialize() -> Dictionary:
	return {"stack": state_stack.duplicate(), "current": current_state, "context": global_context.duplicate()}

## 状态栈反序列化（帧范围校验 + 空栈安全回退 BOOT_INIT）
func deserialize(serialized_state: Dictionary) -> void:
	var raw_stack: Array = serialized_state.get("stack", [EngineState.BOOT_INIT])
	state_stack = []
	for raw_state in raw_stack:
		var state_value := int(raw_state)
		if state_value >= EngineState.BOOT_INIT and state_value <= EngineState.PAUSED_MODAL:
			state_stack.append(state_value as EngineState)
	if state_stack.is_empty():
		# 防止持久化数据全部无效导致状态栈为空而违反栈顶单活不变式
		state_stack.append(EngineState.BOOT_INIT)
	var current_value := int(serialized_state.get("current", state_stack.back()))
	if current_value >= EngineState.BOOT_INIT and current_value <= EngineState.PAUSED_MODAL:
		current_state = current_value as EngineState
	else:
		current_state = state_stack.back()
	global_context = Dictionary(serialized_state.get("context", {}))
