# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · 账号域协议契约)
# 文件路径: res://backend/contracts/protocols/account_protocol.gd
# 架构定位: Declarative Protocol Contract / Action Constants
# 依赖与触发: 上游: AccountProtocolHandler, RealAuthService, BackendProtocolCatalog | 下游: 无
# 职责说明: 单源声明账号域与登录主页环节的全部协议域名、动作常量及标准化载荷字段键
# 退出语义与设计依据: 纯静态契约常量类；设计依据: 统一协议目录与防遗漏接线契约 (Inv-FE-BE-CONTRACT-1)
# ==============================================================================

## AccountProtocol：账号认证、游客模式、角色槽位查询及账号首页视图模型协议契约
class_name AccountProtocol
extends RefCounted

const DOMAIN: String = "account" # 账号域调度标识

const ACTION_REGISTER_ACCOUNT: String = "REGISTER_ACCOUNT" # 注册账号动作标识
const ACTION_LOGIN_LOCAL: String = "LOGIN_LOCAL" # 本地密码登录动作标识
const ACTION_LOGIN_COMPOSITE: String = "LOGIN_COMPOSITE" # 复合登录或自动注册动作标识
const ACTION_LOGIN_GUEST: String = "LOGIN_GUEST" # 游客快捷登录动作标识
const ACTION_LIST_CHARACTERS: String = "LIST_CHARACTERS" # 查询账号绑定角色槽位列表动作标识
const ACTION_CLEAR_SLOT: String = "CLEAR_SLOT" # 清理指定角色槽位动作标识
const ACTION_LOGOUT_ACCOUNT: String = "LOGOUT_ACCOUNT" # 退出当前账号并撤销运行期凭据动作标识
const ACTION_GET_ACCOUNT_HOME_VIEW_MODEL: String = "GET_ACCOUNT_HOME_VIEW_MODEL" # 拉取账号首页展示视图模型动作标识

const KEY_USERNAME: String = "username" # 请求字段：账号用户名
const KEY_PASSWORD_PLAIN: String = "password_plain" # 请求字段：明文凭据载荷
const KEY_DEVICE_FINGERPRINT: String = "device_fingerprint" # 请求字段：设备指纹
const KEY_AUTO_LOGIN: String = "auto_login" # 请求字段：注册成功后是否自动登录
const KEY_SLOT_ID: String = "slot_id" # 请求字段：槽位标识
const KEY_LOCALE: String = "locale" # 请求字段：界面本地化语言码
