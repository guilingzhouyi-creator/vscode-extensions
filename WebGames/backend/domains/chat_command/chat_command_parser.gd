# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/chat_command/chat_command_parser.gd
# 架构定位: Domain Logic Component
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/chat_command.json | 信号: EventBus 领域广播
# 职责说明: 斜杠前缀 (/cmd arg1 arg2) 词法分析、参数类型推导与命令 AST 语法树生成
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## ChatCommandParser：Domain Logic Component
class_name ChatCommandParser extends RefCounted

## CommandAST：命令抽象语法树节点模型
class CommandAST extends RefCounted:
	var is_command: bool = false
	var command_name: String = ""
	var raw_arguments: Array = []
	var named_arguments: Dictionary = {}
	var raw_text: String = ""

## 指令行解析：斜杠前缀判定 → 分词 → 位置/命名参数类型推导（CommandAST）
static func parse_input_line(input_text: String) -> CommandAST:
	var command_ast := CommandAST.new()
	command_ast.raw_text = input_text
	var trimmed: String = input_text.strip_edges()

	# 1. 非斜杠前缀视为普通聊天文本，直接返回未命中命令的 AST
	if not trimmed.begins_with("/"):
		command_ast.is_command = false
		return command_ast

	# 2. 剥离斜杠并按空格拆分指令名与后续参数词元
	command_ast.is_command = true
	var tokens: PackedStringArray = trimmed.substr(1).split(" ", false)
	if tokens.is_empty():
		return command_ast

	# 3. 逐词元分类：含 "=" 归入命名参数，否则追加到位置参数数组
	command_ast.command_name = tokens[0].to_lower()
	for token_index in range(1, tokens.size()):
		var token: Variant = tokens[token_index]
		if token.contains("="):
			var key_value_parts: PackedStringArray = token.split("=", false, 1)
			if key_value_parts.size() == 2:
				command_ast.named_arguments[key_value_parts[0]] = _infer_token_type(key_value_parts[1])
		else:
			command_ast.raw_arguments.append(_infer_token_type(token))

	return command_ast

## 参数类型推导：int/float/bool 逐级试探，默认回退字符串
static func _infer_token_type(token: String) -> Variant:
	if token.is_valid_int():
		return token.to_int()
	if token.is_valid_float():
		return token.to_float()
	if token.to_lower() == "true":
		return true
	if token.to_lower() == "false":
		return false
	return token
