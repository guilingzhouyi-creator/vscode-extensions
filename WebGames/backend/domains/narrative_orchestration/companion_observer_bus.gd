# ==============================================================================
# 模块归属: 业务领域层 (Domains · 剧情、任务与社交集群 (Narrative & Social))
# 文件路径: res://backend/domains/narrative_orchestration/companion_observer_bus.gd
# 架构定位: Domain Event Bus / Observer Infrastructure
# 依赖与触发: 上游: AgentPlaythroughSession, AuthoritativeHudSyncService | 下游:
# CompanionBlackboxRecorder, ModWorkbenchView | 配置: 无 | 信号: 无
# 职责说明: 非侵入式伴侣观察事件总线；维护真定长环形回溯队列（MAX_CAPACITY = 32）与观察者清单，
#           实现推演步进、回滚、完结事件的 O(1) 取模滚动覆盖、非阻塞只读分发与尾部事件保序溯源，
#           避免 pop_front() 数组移位开销。
# 退出语义与设计依据: 伴侣观察总线定长环形缓冲与只读事件分发规范 (Inv-RING-BUFFER-BOUNDED-2, Inv-OBSERVER-BUS-FORWARD-1)
# ==============================================================================

## CompanionObserverBus：Domain Event Bus / Observer Infrastructure
class_name CompanionObserverBus
extends RefCounted

const MAX_CAPACITY: int = 32

static var _instance: CompanionObserverBus = null

var _slots: Array[Dictionary] = []
var _head: int = 0
var _count: int = 0
var _observers: Array[Callable] = []

# ==============================================================================
# 一、单例生命周期管理
# ==============================================================================

## 获取全局伴侣观察总线单例
static func get_instance() -> CompanionObserverBus:
	if _instance == null:
		_instance = CompanionObserverBus.new()
	return _instance

## 测试隔离专用：重置单例状态与观察者清单
static func reset_for_tests() -> void:
	if _instance != null:
		_instance.clear_history()
		_instance._observers.clear()
	_instance = null

func _init() -> void:
	_slots.resize(MAX_CAPACITY)
	_head = 0
	_count = 0
	_observers.clear()

# ==============================================================================
# 二、观察者注册与注销
# ==============================================================================

## 注册非侵入式观察回调 (Callable 接收 event_type: String, payload: Dictionary)
func register_observer(observer_callback: Callable) -> void:
	if not observer_callback.is_valid():
		return
	if not _observers.has(observer_callback):
		_observers.append(observer_callback)

## 注销指定观察回调
func unregister_observer(observer_callback: Callable) -> void:
	if _observers.has(observer_callback):
		_observers.erase(observer_callback)

# ==============================================================================
# 三、非侵入式只读事件广播与历史追溯 (O(1) 滚动覆盖)
# ==============================================================================

## 广播推演事件：O(1) 原位更新环形槽位并按需向观察者分发只读副本
func broadcast_event(event_type: String, payload: Dictionary) -> void:
	_broadcast_internal(event_type, payload, true)

## 广播已由调用方独占持有的字典载荷：省去多余深拷贝（零观察者时仅存环形槽位）
func broadcast_owned_event(event_type: String, owned_payload: Dictionary) -> void:
	_broadcast_internal(event_type, owned_payload, false)

## 内部广播实现：O(1) 覆写环形槽位并按需向观察者分发只读副本
func _broadcast_internal(event_type: String, payload: Dictionary, should_clone_for_slot: bool) -> void:
	var slot_entry: Dictionary = _slots[_head]
	slot_entry["event_type"] = event_type
	slot_entry["payload"] = payload.duplicate(true) if should_clone_for_slot else payload
	slot_entry["timestamp"] = int(Time.get_unix_time_from_system())
	_head = (_head + 1) % MAX_CAPACITY
	_count = mini(MAX_CAPACITY, _count + 1)

	if not _observers.is_empty():
		var read_only_payload: Dictionary = payload.duplicate(true)
		for observer_callback in _observers:
			if observer_callback.is_valid():
				observer_callback.call(event_type, read_only_payload)

## 获取最近事件尾部切片（默认截取最近 8 条，严格按时间序保序排列）
func get_recent_events(limit: int = 8) -> Array[Dictionary]:
	var effective_limit: int = mini(limit, _count)
	if effective_limit <= 0:
		return []

	var recent_events: Array[Dictionary] = []
	recent_events.resize(effective_limit)
	var start_index: int = (_head - effective_limit + MAX_CAPACITY) % MAX_CAPACITY
	for offset in range(effective_limit):
		var slot_index: int = (start_index + offset) % MAX_CAPACITY
		recent_events[offset] = _slots[slot_index]
	return recent_events

## 清空环形队列历史记录（原位复用槽位字典，循环零分配）
func clear_history() -> void:
	for slot_index in range(MAX_CAPACITY):
		if _slots[slot_index] is Dictionary:
			(_slots[slot_index] as Dictionary).clear()
	_head = 0
	_count = 0
