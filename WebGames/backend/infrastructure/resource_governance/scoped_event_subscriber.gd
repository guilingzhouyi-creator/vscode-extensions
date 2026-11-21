# ==============================================================================
# 模块归属: 基础设施层 (Infrastructure · Resource Governance)
# 文件路径: res://backend/infrastructure/resource_governance/scoped_event_subscriber.gd
# 架构定位: Scoped Signal Subscription Manager
# 依赖与触发: 上游: 视图与瞬态业务对象 | 下游: EventSubscriptionToken | 配置: 无 | 信号: 无
# 职责说明: 作用域事件订阅门面：为短生命周期对象（UI 视图、瞬态战斗实体）提供集中订阅托管，
#           在宿主退出或销毁时一键清空全部监听信号。
# 退出语义与设计依据: 有界资源与内存生命周期治理标准
# ==============================================================================

## ScopedEventSubscriber：作用域信号订阅集中托管器
class_name ScopedEventSubscriber extends RefCounted

var _tokens: Array[EventSubscriptionToken] = []
var _is_disposed: bool = false

## 订阅指定信号，并纳管生成的注销令牌
func subscribe(target_signal: Signal, target_callable: Callable) -> bool:
	if _is_disposed or target_signal.is_null() or target_callable.is_null():
		return false
	if target_signal.is_connected(target_callable):
		return false # 防重复绑定

	var connect_error: int = target_signal.connect(target_callable)
	if connect_error != OK:
		return false

	var token := EventSubscriptionToken.new(target_signal, target_callable)
	_tokens.append(token)
	return true

## 解绑指定信号
func unsubscribe_from(target_signal: Signal, target_callable: Callable) -> bool:
	# 倒序遍历以便安全原地移除数组元素
	for token_index in range(_tokens.size() - 1, -1, -1):
		var token: EventSubscriptionToken = _tokens[token_index]
		if token.source_signal == target_signal and token.callable_target == target_callable:
			token.unsubscribe()
			_tokens.remove_at(token_index)
			return true
	return false

## 释放全部托管订阅（宿主销毁或重置时调用）
func clear() -> int:
	var cleared_count: int = 0
	for token in _tokens:
		if token.unsubscribe():
			cleared_count += 1
	_tokens.clear()
	return cleared_count

## 获取当前存活订阅数
func get_active_subscription_count() -> int:
	var count: int = 0
	for token in _tokens:
		if token.is_active:
			count += 1
	return count

## 清理全部托管订阅令牌并标记当前代理已销毁
func dispose() -> void:
	clear()
	_is_disposed = true
