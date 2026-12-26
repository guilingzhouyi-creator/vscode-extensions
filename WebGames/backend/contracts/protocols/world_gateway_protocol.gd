# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · 世界网关域协议契约)
# 文件路径: res://backend/contracts/protocols/world_gateway_protocol.gd
# 架构定位: Declarative Protocol Contract / Action Constants
# 依赖与触发: 上游: WorldGatewayProtocolHandler, RealWorldService, BackendProtocolCatalog | 下游: 无
# 职责说明: 单源声明世界网关入站、模式探测、世界档案增删入界、网关模式切换与 MOD 栈管理协议动作常量
# 退出语义与设计依据: 纯静态契约常量类；设计依据: 世界网关状态机与模式隔离契约 (Inv-GATEWAY-AUTH-2)
# ==============================================================================

## WorldGatewayProtocol：世界网关档案管理、运行模式切换与 MOD 工坊协议契约
class_name WorldGatewayProtocol
extends RefCounted

const DOMAIN: String = "world_gateway" # 世界网关域调度标识

const ACTION_ENTER_GATEWAY: String = "ENTER_GATEWAY" # 进入世界网关动作标识
const ACTION_PROBE_MODES: String = "PROBE_MODES" # 探测单机/联机运行模式就绪度动作标识
const ACTION_LIST_WORLDS: String = "LIST_WORLDS" # 列出账号名下世界档案动作标识
const ACTION_SELECT_MODE: String = "SELECT_MODE" # 选定网关运行模式动作标识
const ACTION_SELECT_OR_CREATE_WORLD: String = "SELECT_OR_CREATE_WORLD" # 选定或新建单机世界档案动作标识
const ACTION_ATTACH_READY_CHARACTER: String = "ATTACH_READY_CHARACTER" # 挂载已就绪角色进入世界网关动作标识
const ACTION_ENTER_WORLD: String = "ENTER_WORLD" # 正式进入世界实例动作标识
const ACTION_DELETE_WORLD: String = "DELETE_WORLD" # 删除非活跃世界档案动作标识
const ACTION_EXIT_WORLD_TO_GATEWAY: String = "EXIT_WORLD_TO_GATEWAY" # 退出活跃世界返回网关动作标识
const ACTION_SWITCH_GATEWAY_MODE: String = "SWITCH_GATEWAY_MODE" # 清洗叠层并切换运行网关模式动作标识
const ACTION_DISCOVER_MODS: String = "DISCOVER_MODS" # 发现并预览候选 MOD 包动作标识
const ACTION_PRECHECK_MODS: String = "PRECHECK_MODS" # 执行多 MOD 栈静态预检动作标识
const ACTION_LIST_INSTALLED_MODS: String = "LIST_INSTALLED_MODS" # 列出已安装 MOD 包动作标识
const ACTION_SET_MOD_SELECTION: String = "SET_MOD_SELECTION" # 设定当前会话启用 MOD 集合动作标识
const ACTION_GET_WORLD_MOD_DIAGNOSTICS: String = "GET_WORLD_MOD_DIAGNOSTICS" # 获取世界 MOD 诊断信息动作标识
const ACTION_VERIFY_REALM_MANIFEST: String = "VERIFY_REALM_MANIFEST" # 校验联机界域清单签名动作标识
const ACTION_LIST_REMOTE_REALMS: String = "LIST_REMOTE_REALMS" # 拉取联机界域只读卡片列表动作标识
const ACTION_CREATE_MOD_PACK: String = "CREATE_MOD_PACK" # 创建合规 MOD 目录骨架动作标识
const ACTION_PACK_MOD_KMOD: String = "PACK_MOD_KMOD" # 将 MOD 打包为归档包动作标识
const ACTION_INSTALL_MOD_PACK: String = "INSTALL_MOD_PACK" # 安装指定 MOD 归档包动作标识
const ACTION_DELETE_MOD_PACK: String = "DELETE_MOD_PACK" # 卸载删除指定 MOD 包动作标识
const ACTION_UPDATE_MOD_MANIFEST: String = "UPDATE_MOD_MANIFEST" # 更新 MOD 清单元数据动作标识
