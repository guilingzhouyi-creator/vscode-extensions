# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/solvers/pagination_slice_solver.gd
# 架构定位: Headless Discrete Solver / Numerical Calculator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: world_navigation | 配置:
# config/domains/world_state.json | 信号: EventBus 领域广播
# 职责说明: 内存集合分页切片算法求解器，严密计算总页数、首尾边界、游标与切片子集。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## PaginationSliceSolver：Headless Discrete Solver / Numerical Calculator
class_name PaginationSliceSolver
extends RefCounted

## 对源数组进行分页切片并返回标准 PagedResultDTO 载荷
## 守卫边界：防 null、防负数索引、尺寸钳制 1..50、防止切片超界
static func slice_array(source_array: Array, query: PaginationQueryDTO) -> PagedResultDTO:
	# 1. 钳制分页尺寸与页码边界并初始化默认分页查询
	var paged_result := PagedResultDTO.new()
	var effective_query := query
	if effective_query == null:
		effective_query = PaginationQueryDTO.make_default()

	var page_size: int = clampi(effective_query.page_size, PaginationQueryDTO.MIN_PAGE_SIZE, PaginationQueryDTO.MAX_PAGE_SIZE)
	var page_index: int = maxi(0, effective_query.page_index)

	paged_result.page_index = page_index
	paged_result.page_size = page_size

	# 2. 处理空数组或空输入时的零页边界返回
	if source_array == null or source_array.is_empty():
		paged_result.total_count = 0
		paged_result.total_pages = 0
		paged_result.has_next = false
		paged_result.has_prev = false
		paged_result.next_cursor = ""
		paged_result.items = []
		return paged_result

	# 3. 计算总页数与起止切片索引并返回分页结果与下一页游标
	var total_count: int = source_array.size()
	paged_result.total_count = total_count
	paged_result.total_pages = ceili(float(total_count) / float(page_size))

	var start_index: int = page_index * page_size
	if start_index >= total_count:
		paged_result.has_next = false
		paged_result.has_prev = page_index > 0
		paged_result.next_cursor = ""
		paged_result.items = []
		return paged_result

	var end_index: int = mini(start_index + page_size, total_count)
	paged_result.items = source_array.slice(start_index, end_index)
	paged_result.has_next = end_index < total_count
	paged_result.has_prev = page_index > 0
	paged_result.next_cursor = str(page_index + 1) if paged_result.has_next else ""

	return paged_result
