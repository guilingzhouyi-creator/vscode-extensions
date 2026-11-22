# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/inventory/item_attribute_registry.gd
# 架构定位: Domain Registry / Specification Catalog
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/inventory.json | 信号: EventBus 领域广播
# 职责说明: 加载 config/domains/item_attributes.json 中的属性全量定义，支持热重载与快速索引。 倒置区间定义（value_min > value_max）
# 拒绝登记并告警（Inv-VD-3 区间有序不变量）。
# 退出语义与设计依据: 业务域第一性原理 / 架构设计规范
# ==============================================================================

## ItemAttributeRegistry：Domain Registry / Specification Catalog
class_name ItemAttributeRegistry
extends RefCounted

# ==============================================================================
# 一、单例与状态
# ==============================================================================

static var _shared: ItemAttributeRegistry = null

var _definitions: Dictionary = {}

## 共享注册表单例（懒加载 + 首次重载配置）
static func get_shared() -> ItemAttributeRegistry:
	if _shared == null:
		_shared = ItemAttributeRegistry.new()
		_shared.reload_configuration()
	return _shared

## 重载属性定义：解析 item_attributes.json，倒置区间（Inv-VD-3）拒绝登记并告警
func reload_configuration() -> void:
	_definitions.clear()
	var raw_attributes: Dictionary = GameConfig.get_dict("domains.item_attributes", "attributes", {})
	for attribute_uid_key in raw_attributes.keys():
		var raw_item: Variant = raw_attributes[attribute_uid_key]
		if not (raw_item is Dictionary):
			continue
		var definition := ItemAttributeDefinition.from_dto(raw_item as Dictionary)
		if definition.attribute_uid.is_empty():
			definition.attribute_uid = str(attribute_uid_key)
		# clamp 区间有序不变量（Inv-VD-3）——value_min > value_max 的倒置定义
		# 拒绝登记并告警（旧实现静默登记 → 求值 clampf 恒返 value_max 的静默数值错误）
		if definition.value_min > definition.value_max:
			ErrorReporter.emit_error("inventory", "INVALID_RANGE", TemplateFormatter.format("item_attributes: inverted range defined for {attr_uid}: value_min({min}) > value_max({max}); registration rejected.", {"attr_uid": str(attribute_uid_key), "min": definition.value_min, "max": definition.value_max}))
			continue
		_definitions[str(attribute_uid_key)] = definition

# ==============================================================================
# 二、查询接口
# ==============================================================================

## 按属性 UID 取定义（空表先重载；未登记返回 null）
func get_definition(attribute_uid: String) -> ItemAttributeDefinition:
	if _definitions.is_empty():
		reload_configuration()
	return _definitions.get(attribute_uid, null)

## 属性 UID 是否已登记（空表先重载）
func has_definition(attribute_uid: String) -> bool:
	if _definitions.is_empty():
		reload_configuration()
	return _definitions.has(attribute_uid)

## 全量定义副本（防外部突变）
func get_all_definitions() -> Dictionary:
	if _definitions.is_empty():
		reload_configuration()
	return _definitions.duplicate()
