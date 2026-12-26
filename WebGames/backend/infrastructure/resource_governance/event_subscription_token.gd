# ==============================================================================
# 模块归属: 基础设施层 (Infrastructure · Resource Governance)
# 文件路径: res://backend/infrastructure/resource_governance/event_subscription_token.gd
# 架构定位: Signal Subscription Lifecycle Token
# 依赖与触发: 上游: ScopedEventSubscriber | 下游: Godot Signal | 配置: 无 | 信号: 无
# 职责说明: 资源域事件订阅治理令牌：绑定信号源与目标回调，确保销毁时幂等断连，
#           避免跨域悬挂信号回调。
# 退出语义与设计依据: 有界资源与内存生命周期治理标准
# ==============================================================================

## EventSubscriptionToken：信号订阅生命周期托管令牌
class_name EventSubscriptionToken extends RefCounted

var source_signal: Signal
var callable_target: Callable
var is_active: bool = false

func _init(target_signal: Signal = Signal(), target_callable: Callable = Callable()) -> void:
	source_signal = target_signal
	callable_target = target_callable
	is_active = (not target_signal.is_null()) and (not target_callable.is_null())

## 安全注销订阅，保证幂等性与零崩溃
func unsubscribe() -> bool:
	if not is_active:
		return false
	if (not source_signal.is_null()) and (not callable_target.is_null()):
		if source_signal.is_connected(callable_target):
			source_signal.disconnect(callable_target)
	is_active = false
	return true
