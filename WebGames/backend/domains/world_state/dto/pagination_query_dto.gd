# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/dto/pagination_query_dto.gd
# 架构定位: Value Object DTO / Data Transport Model
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: world_navigation | 配置:
# config/domains/world_state.json | 信号: EventBus 领域广播
# 职责说明: 分页与游标查询请求传输对象，定义通用切片参数与边界守卫。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## PaginationQueryDTO：Value Object DTO / Data Transport Model
class_name PaginationQueryDTO
extends RefCounted

const MIN_PAGE_SIZE: int = 1
const MAX_PAGE_SIZE: int = 50
const DEFAULT_PAGE_SIZE: int = 10

var page_index: int = 0
var page_size: int = DEFAULT_PAGE_SIZE
var cursor_token: String = ""
var filter_tag: String = ""

## 构造分页查询请求传输对象
func _init(initial_page_index: int = 0, initial_page_size: int = DEFAULT_PAGE_SIZE, initial_cursor_token: String = "", initial_filter_tag: String = "") -> void:
	page_index = maxi(0, initial_page_index)
	page_size = clampi(initial_page_size, MIN_PAGE_SIZE, MAX_PAGE_SIZE)
	cursor_token = initial_cursor_token
	filter_tag = initial_filter_tag

## 序列化当前对象为通用字典传输结构
func to_dto() -> Dictionary:
	return {
		"page_index": page_index,
		"page_size": page_size,
		"cursor_token": cursor_token,
		"filter_tag": filter_tag
	}

## 从输入字典反序列化还原传输对象
static func from_dto(serialized_payload: Dictionary) -> PaginationQueryDTO:
	var raw_index := int(serialized_payload.get("page_index", 0))
	var raw_size := int(serialized_payload.get("page_size", DEFAULT_PAGE_SIZE))
	var cursor := String(serialized_payload.get("cursor_token", ""))
	var filter := String(serialized_payload.get("filter_tag", ""))
	return PaginationQueryDTO.new(raw_index, raw_size, cursor, filter)

## 创建并返回包含默认字段的空白实体模型
static func make_default(size: int = DEFAULT_PAGE_SIZE) -> PaginationQueryDTO:
	return PaginationQueryDTO.new(0, size, "", "")
