# ==============================================================================
# 模块归属: 基础设施层 (Infrastructure · Identity Provider)
# 文件路径: res://backend/infrastructure/id_generator.gd
# 架构定位: Snowflake-Style UUID Generator
# 依赖与触发: 上游: ItemLoaderPipeline, CombatCore, NetworkAdapter | 下游: 无
#           配置: 无 | 信号: 无
# 职责说明: 消除「前缀 + 毫秒时间戳」自造 ID 在同一毫秒内的碰撞风险。同一毫秒内首次生成
#           保持 "<prefix><毫秒>" 格式，后续追加自增序号后缀 "_<n>"；若以时间戳作为哈希签名因子
#           （如审计令牌），应继续直接使用固定毫秒时间戳。
# 退出语义与设计依据: 全局实体唯一标识规范
# ==============================================================================

## IdGenerator：Snowflake-Style UUID Generator
class_name IdGenerator extends RefCounted

# ==============================================================================
# 一、状态
# ==============================================================================

static var _last_tick_milliseconds: int = -1  # 上一次生成的时间戳（毫秒，同毫秒碰撞检测基准）
static var _same_tick_count: int = 0  # 同毫秒内已生成次数（追加序号来源）

# ==============================================================================
# 二、核心生成算法
# ==============================================================================

## 生成 "<prefix><毫秒时间戳>"；同毫秒重复调用时追加 "_<序号>" 保证进程内唯一
static func next_id(prefix: String) -> String:
	var tick := Time.get_ticks_msec()
	if tick == _last_tick_milliseconds:
		_same_tick_count += 1
	else:
		_last_tick_milliseconds = tick
		_same_tick_count = 0
	var suffix := str(tick) if _same_tick_count == 0 else str(tick) + "_" + str(_same_tick_count)
	return prefix + suffix
