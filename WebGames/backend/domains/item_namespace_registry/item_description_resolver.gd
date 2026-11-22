# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/item_namespace_registry/item_description_resolver.gd
# 架构定位: Headless Discrete Solver / Numerical Calculator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/item_namespace_registry.json | 信号: EventBus 领域广播
# 职责说明: 基于已注册物品（ItemRegistryCatalog）及其状态生成描述——只读消费注册系统，不反向定义物品核心属性，不绕过注册系统建立独立物品身份。文本生成统一委托给
# CopywritingResolver；本类负责 UNREGISTERED_ITEM 身份校验与已注册字段参数注入白名单。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## ItemDescriptionResolver：Headless Discrete Solver / Numerical Calculator
class_name ItemDescriptionResolver
extends RefCounted

# ==============================================================================
# 一、描述解析入口
# ==============================================================================

## 描述解析：基于已注册物品 + 状态 → 统一文案核心生成描述
## 唯一身份入口：canonical_id 必须存在于 ItemRegistryCatalog（禁独立身份空间）
static func resolve(
	catalog: ItemRegistryCatalog,
	canonical_id: String,
	state: Dictionary = {},
	locale_override: String = ""
) -> Dictionary:
	var prototype: ItemRegistryCatalog.ItemPrototypeTemplate = catalog.get_prototype(str(canonical_id))
	if prototype == null:
		return {"success": false, "code": "UNREGISTERED_ITEM", "canonical_id": canonical_id}

	# 参数注入：仅取 prototype 已注册字段（白名单）+ state 运行时状态；禁新属性定义
	var template_parameters := _build_params(prototype, state)

	# 文本生成：统一文案核心——copy_key 用 english_name（canonical_id
	# 含冒号不符合三段式键规范）；conditions 条件段拼接 + {param} 填充 + 未填充
	# 拦截 + 描述键登记（跨域唯一）均在共享核心一处实现。
	return CopywritingResolver.resolve(
		"item." + prototype.english_name + ".desc", template_parameters, "", locale_override)

## 校验指定物品英文名是否在 copywriting.item 配置表中登记了基础模板
static func has_item_template(english_name: String) -> bool:
	if english_name.is_empty():
		return false
	var template_entry: Dictionary = GameConfig.get_dict(GameConfigTables.COPYWRITING_ITEM, english_name, {})
	return not template_entry.is_empty()

# ==============================================================================
# 二、参数注入（白名单）
# ==============================================================================

## 参数注入：仅取 prototype 已注册字段（白名单）+ state 运行时状态；禁新属性定义
static func _build_params(prototype: ItemRegistryCatalog.ItemPrototypeTemplate, state: Dictionary) -> Dictionary:
	var template_parameters: Dictionary = {
		"name": str(prototype.english_name),
		"tier_rank": prototype.tier_rank,
		"mass_kg": prototype.default_mass_kg,
		"volume_slots": prototype.default_volume_slots,
		"market_value": prototype.base_market_value,
	}
	for state_key in state.keys():
		template_parameters[state_key] = state[state_key]
	return template_parameters
