# ==============================================================================
# 模块归属: 前端领域边界层 (Frontend · Domain Boundary Contracts)
# 文件路径: res://frontend/domain_boundary/contracts/lifecycle_error_snapshot.gd
# 架构定位: Boot Error & Connection Recovery Snapshot Contract
# 依赖与触发: 上游: AppBootstrap, NavManager, RealVersionService | 下游: AppErrorView,
# ConnectionRecoveryOverlay
# 职责说明: 承载冷启动失败、版本不兼容与网络断线重连提示所需的只读故障/恢复展示字段。
# 退出语义与设计依据: 表现层零业务异常裁决与快照双向序列化对等原则
# ==============================================================================

## LifecycleErrorSnapshot：启动故障与断线重连只读快照
class_name LifecycleErrorSnapshot
extends "res://frontend/domain_boundary/contracts/frontend_snapshot.gd"

const SCHEMA_VERSION: int = 1

var error_code: String = ""
var title_key: String = ""
var message_key: String = ""
var detail_text: String = ""
var is_retryable: bool = true
var retry_attempt: int = 0
var max_retry_attempts: int = 3

## 将当前故障恢复快照序列化为等价字典结构
func to_dictionary() -> Dictionary:
	return {
		"schema_version": SCHEMA_VERSION,
		"error_code": error_code,
		"title_key": title_key,
		"message_key": message_key,
		"detail_text": detail_text,
		"is_retryable": is_retryable,
		"retry_attempt": retry_attempt,
		"max_retry_attempts": max_retry_attempts
	}

## 从故障字典反序列化为强类型 LifecycleErrorSnapshot
static func from_dictionary(snapshot_payload: Dictionary) -> LifecycleErrorSnapshot:
	var instance_entity := LifecycleErrorSnapshot.new()
	instance_entity.error_code = read_string(snapshot_payload, "error_code", "")
	instance_entity.title_key = read_string(snapshot_payload, "title_key", "")
	instance_entity.message_key = read_string(snapshot_payload, "message_key", "")
	instance_entity.detail_text = read_string(snapshot_payload, "detail_text", "")
	instance_entity.is_retryable = read_bool(snapshot_payload, "is_retryable", true)
	instance_entity.retry_attempt = maxi(0, read_int(snapshot_payload, "retry_attempt", 0))
	instance_entity.max_retry_attempts = maxi(1, read_int(snapshot_payload, "max_retry_attempts", 3))
	return instance_entity
