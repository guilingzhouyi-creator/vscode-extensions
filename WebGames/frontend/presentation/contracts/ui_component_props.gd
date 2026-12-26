# ==============================================================================
# 模块归属: 前端表现层契约 (Frontend · Presentation Contracts)
# 文件路径: res://frontend/presentation/contracts/ui_component_props.gd
# 架构定位: Unified Reusable Component Props Contract
# 依赖与触发: 上游: 全域 K* 组件与 BaseScreen 视图 | 下游: 无（纯表现配置载体）
# 职责说明: 为可复用原子组件提供统一 Props 注入结构，支持零耦合实例化与热配置驱动。
# 退出语义与设计依据: 高复用原子组件统一契约与双向序列化对等规范
# ==============================================================================

## UIComponentProps：通用可复用组件标准化属性输入契约
class_name UIComponentProps
extends RefCounted

var component_identifier: String = ""
var label_key: String = ""
var hint_key: String = ""
var disabled: bool = false
var style_variant: String = "default"
var payload: Dictionary = {}

## 序列化为等价属性字典供组件 apply_props 与测试校验使用
func to_dictionary() -> Dictionary:
	return {
		"component_identifier": component_identifier,
		"label_key": label_key,
		"hint_key": hint_key,
		"disabled": disabled,
		"style_variant": style_variant,
		"payload": payload.duplicate(true)
	}

## 从属性字典构造强类型 UIComponentProps，缺省键安全回退默认值
static func from_dictionary(props_payload: Dictionary) -> UIComponentProps:
	var instance_entity := UIComponentProps.new()
	instance_entity.component_identifier = str(props_payload.get("component_identifier", ""))
	instance_entity.label_key = str(props_payload.get("label_key", ""))
	instance_entity.hint_key = str(props_payload.get("hint_key", ""))
	instance_entity.disabled = bool(props_payload.get("disabled", false))
	instance_entity.style_variant = str(props_payload.get("style_variant", "default"))
	var raw_payload: Variant = props_payload.get("payload", {})
	if raw_payload is Dictionary:
		instance_entity.payload = (raw_payload as Dictionary).duplicate(true)
	return instance_entity
