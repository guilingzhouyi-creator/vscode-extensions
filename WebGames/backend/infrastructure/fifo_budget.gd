# ==============================================================================
# 模块归属: 基础设施层 (Infrastructure · Core Engine)
# 文件路径: res://backend/infrastructure/fifo_budget.gd
# 架构定位: Pure Bounded Container Trimming Utility
# 依赖与触发: 上游: IdempotencyController, 审计/台账容器 | 下游: 无 | 配置: 无 | 信号: 无
# 职责说明: 幂等台账/审计容器超容裁剪的统一实现——单次 keys 快照后按插入序
#           擦除最旧溢出项（Dictionary 保持插入序），避免循环内重建 keys 数组。
# 退出语义与设计依据: WebGames 基础设施有界容器裁剪规范
# ==============================================================================

## FifoBudget：有界 Dictionary 最旧先出裁剪工具
class_name FifoBudget
extends RefCounted

## 最旧先出裁剪：容器尺寸 > max_entries 时擦除最旧溢出项，返回擦除数。
## max_entries < 0 视为无界（零操作，支持「不裁剪」语义）；未溢出零操作零分配。
## 语义与逐轮擦除 keys()[0] 等价（均按 Dictionary 插入序取最旧键）。
static func trim_oldest(container: Dictionary, max_entries: int) -> int:
	if max_entries < 0:
		return 0
	var over: int = container.size() - max_entries
	if over <= 0:
		return 0
	# 单次快照键数组后按插入序裁剪，避免循环内反复调用 keys() 产生 O(k*N) 拷贝开销
	var keys := container.keys()
	for entry_index in range(over):
		container.erase(keys[entry_index])
	return over
