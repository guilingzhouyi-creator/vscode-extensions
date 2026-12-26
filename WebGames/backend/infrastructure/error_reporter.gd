# ==============================================================================
# 模块归属: 基础设施层 (Infrastructure · Error Governance)
# 文件路径: res://backend/infrastructure/error_reporter.gd
# 架构定位: Error Code Registry / Reporter
# 依赖与触发: 上游: 全域后端与前端边界 | 下游: ErrorCodeRegistry, EventBusCore, GameConfig
#           配置: config/infrastructure/errors_catalog.json | 信号: 严重错误结构化日志广播
# 职责说明: 统一全域运行时异常与错误上报入口，将零散 push_error/push_warning 调用
#           收敛至 EventBus 结构化日志通道，执行错误码登记校验与 i18n 解析（Inv-LG-1, Inv-LG-2）。
# 退出语义与设计依据: 错误码统一与可证伪契约
# ==============================================================================

## ErrorReporter：Error Code Registry / Reporter
class_name ErrorReporter extends RefCounted

# ==============================================================================
# 一、统一错误上报入口
# ==============================================================================

## 统一错误上报入口：构造带 error_code 的 LogRecordDTO 并走统一通道广播
## error_code 必须为 errors_catalog.json 已登记常量（未登记回退 ERR_UNKNOWN 并遥测计数）；
## message 语义（Inv-LG-2）：已登记码经 i18n 解析，未登记码回退调用方文本（保留诊断信息）
static func emit_error(
	channel: String,
	error_code: String,
	message: String = "",
	context: Dictionary = {}
) -> void:
	var entry := ErrorCodeRegistry.lookup(error_code)
	var final_code := error_code
	var final_message := message
	if entry == null:
		# 未登记错误码：回退 ERR_UNKNOWN 并遥测计数；message 回退调用方文本，空则保留原始码本体
		ErrorCodeRegistry.report_unregistered(error_code)
		final_code = LogConstants.ERR_CODE_UNKNOWN
		if final_message.is_empty():
			final_message = error_code
	else:
		# 已登记码：i18n 解析（MOD覆写/i18n词典 -> narratives.errors -> 调用方文本 -> 码本体）并按 context 填充命名占位符
		final_message = _resolve_message(final_code, message, context)

	var record := LogRecordDTO.new()
	record.level = entry.severity if entry != null else LogConstants.LEVEL_LOWER_ERROR
	record.channel = channel
	record.error_code = final_code
	record.message = StatisticsMathLib.scrub_inline_secrets(final_message)
	# 所有权隔离 + 构造期脱敏（Inv-LS-2）：
	# 保留动态诊断信息与未登记码本体至 context，避免静态模板抹杀排查线索
	var final_context := context.duplicate(true)
	if not message.is_empty() and final_message != message:
		final_context[LogConstants.KEY_DIAGNOSTIC_DETAIL] = message
	if entry == null and error_code != LogConstants.ERR_CODE_UNKNOWN:
		final_context[LogConstants.KEY_UNREGISTERED_CODE] = error_code
	var redacted := RedactionRule.apply(final_context)
	record.context = redacted["dict"]

	EventBusCore.get_instance().emit_log_record(record)

# ==============================================================================
# 二、消息本地化解析
# ==============================================================================

## message 本地化解析：优先查激活 MOD 与 i18n.<locale> 词典，再回退 narratives.errors 表，
## 最后回退调用方文案或错误码本体，并使用 context 对 {param_name} 执行插值
static func _resolve_message(error_code: String, fallback: String, context: Dictionary = {}) -> String:
	var entry := ErrorCodeRegistry.lookup(error_code)
	if entry != null and not entry.message_key.is_empty():
		var dot_key := entry.message_key.replace("/", ".")
		var i18n_hit := GameConfig.lookup_i18n_template(dot_key)
		if not i18n_hit.is_empty():
			return TemplateFormatter.format(i18n_hit, context)
		var hit := _resolve_message_key(entry.message_key)
		if not hit.is_empty():
			return TemplateFormatter.format(hit, context)
	if not fallback.is_empty():
		return TemplateFormatter.format(fallback, context)
	return error_code

## message_key 形态 "errors/<key>" 按 GameConfig 表约定解析：表 narratives.errors + 路径 <key>；
## 无斜杠形态视为 narratives.errors 表内路径
static func _resolve_message_key(message_key: String) -> String:
	var parts := message_key.split("/")
	if parts.size() >= 2:
		var table := LogConstants.CFG_NARRATIVES_PREFIX + parts[0]
		var path := "/".join(parts.slice(1))
		return GameConfig.get_string(table, path, "")
	return GameConfig.get_string(LogConstants.CFG_NARRATIVES_ERRORS, message_key, "")

## 便捷错误/告警广播入口（默认通道 infrastructure）
static func emit(error_code: String, context: Dictionary = {}, message: String = "") -> void:
	emit_error(LogConstants.CHANNEL_INFRASTRUCTURE, error_code, message, context)
