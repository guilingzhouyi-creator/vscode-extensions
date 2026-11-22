# ==============================================================================
# 模块归属: 测试与工程化工具层 (Dev Harness · 快照测试工程模式)
# 文件路径: res://dev_harness/snapshot_mode/test_snapshot_builder.gd
# 架构定位: Fluent Builder / State Synthesizer
# 依赖与触发: 触发方: 测试用例 / 开发者脚本 | 下游: TestSnapshotBundleDTO
# 职责说明: 提供链式快照构造器，支持按领域维度快速定制测试快照状态。
# 退出语义与设计依据: build() 输出 TestSnapshotBundleDTO | 设计依据: 快照测试构造器契约
# ==============================================================================

## TestSnapshotBuilder：流畅式测试快照状态构造器
class_name TestSnapshotBuilder
extends RefCounted

var _bundle: TestSnapshotBundleDTO = null

func _init(snapshot_id: String = "BUILDER_SNAPSHOT") -> void:
	_bundle = TestSnapshotBundleDTO.new()
	_bundle.snapshot_id = snapshot_id
	_bundle.timestamp_utc = int(Time.get_unix_time_from_system())

## 静态构造入口
static func create(snapshot_id: String = "BUILDER_SNAPSHOT") -> RefCounted:
	var normalized_id := snapshot_id.strip_edges()
	if normalized_id.is_empty():
		normalized_id = "BUILDER_SNAPSHOT"
	return new(normalized_id)

## 设置快照描述
func with_description(description_text: String) -> RefCounted:
	_bundle.description = description_text
	return self

## 设置账号与世界槽位信息
func with_account(account_id: String, username: String = "", world_id: String = "WORLD_DEFAULT_SP_01", slot_id: String = "SLOT_01") -> RefCounted:
	_bundle.account_id = account_id
	_bundle.username = username if not username.is_empty() else account_id
	_bundle.world_id = world_id
	_bundle.slot_id = slot_id
	return self

## 设置角色元数据
func with_character(character_name_text: String, race: String = "HUMAN", gender: String = "MALE", level: int = 1) -> RefCounted:
	_bundle.character_name = character_name_text
	_bundle.character_id = "CHAR_" + character_name_text
	_bundle.race_id = race
	_bundle.gender = gender
	_bundle.level = level
	return self

## 设置六维属性
func with_attributes(attribute_map: Dictionary) -> RefCounted:
	for attribute_key in attribute_map.keys():
		_bundle.attributes[attribute_key] = attribute_map[attribute_key]
	return self

## 设置生命值
func with_hp(current: float, maximum_value: float) -> RefCounted:
	_bundle.physiology_data["current_hp"] = current
	_bundle.physiology_data["max_hp"] = maximum_value
	return self

## 设置魔力值
func with_mp(current: float, maximum_value: float) -> RefCounted:
	_bundle.physiology_data["current_mp"] = current
	_bundle.physiology_data["max_mp"] = maximum_value
	return self

## 设置耐力值
func with_stamina(current: float, maximum_value: float = 100.0) -> RefCounted:
	_bundle.physiology_data["stamina"] = current
	_bundle.physiology_data["max_stamina"] = maximum_value
	return self

## 设置理智值
func with_sanity(sanity: float) -> RefCounted:
	_bundle.physiology_data["sanity"] = sanity
	return self

## 设置经济钱包资产
func with_wallet(gold: int, monocrystals: int = 0, copper: int = 0, silver: int = 0) -> RefCounted:
	_bundle.wallet_data["gold"] = gold
	_bundle.wallet_data["mana_monocrystals"] = monocrystals
	_bundle.wallet_data["copper"] = copper
	_bundle.wallet_data["silver"] = silver
	return self

## 增加一件背包物品
func with_item(item_data: Dictionary) -> RefCounted:
	_bundle.inventory_items.append(item_data.duplicate(true))
	return self

## 设置地缘位置
func at_location(location_name_text: String, position_x: float = 0.0, position_y: float = 0.0) -> RefCounted:
	_bundle.location_name = location_name_text
	_bundle.coordinates_x = position_x
	_bundle.coordinates_y = position_y
	return self

## 设置目标插入阶段
func at_stage(stage_key: String) -> RefCounted:
	_bundle.target_stage_key = stage_key
	return self

## 增加领域扩展切片
func with_domain_extension(domain_id: String, extension_payload: Dictionary) -> RefCounted:
	_bundle.domain_extensions[domain_id] = extension_payload.duplicate(true)
	return self

## 终结构建，产出只读 DTO
func build() -> TestSnapshotBundleDTO:
	return _bundle
