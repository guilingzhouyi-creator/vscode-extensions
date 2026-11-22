# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · 核心玩法与社交系统协议契约)
# 文件路径: res://backend/contracts/protocols/gameplay_social_protocol.gd
# 架构定位: Declarative Protocol Contract / Action Constants
# 依赖与触发: 上游: GameplayDomainProtocolHandler, GameplaySocialProtocolHandler,
# BackendProtocolCatalog | 下游: 无
# 职责说明: 单源声明战斗、经济、祈愿、任务、制造、魔典、生态、寻路及邮箱/公会/边缘/系统存档/GM 协议常量
# 退出语义与设计依据: 纯静态契约常量类；设计依据: 统一协议全域路由与核心业务交互契约
# ==============================================================================

## GameplaySocialProtocol：核心玩法 8 域与社交/存档/GM 5 域统一协议动作契约
class_name GameplaySocialProtocol
extends RefCounted

## 领域标识常量
const DOMAIN_COMBAT: String = "combat"
const DOMAIN_ECONOMY: String = "economy"
const DOMAIN_GACHA: String = "gacha"
const DOMAIN_QUEST: String = "quest"
const DOMAIN_CRAFTING: String = "crafting"
const DOMAIN_GRIMOIRE: String = "grimoire"
const DOMAIN_MONSTER_ECOLOGY: String = "monster_ecology"
const DOMAIN_WORLD_NAVIGATION: String = "world_navigation"
const DOMAIN_MAIL: String = "mail"
const DOMAIN_GUILD: String = "guild"
const DOMAIN_MISC_EDGE: String = "misc_edge"
const DOMAIN_SYSTEM_SAVE: String = "system_save"
const DOMAIN_GM_COMMAND: String = "gm_command"

## 核心玩法域动作常量
const ACTION_GET_COMBAT_SNAPSHOT: String = "GET_COMBAT_SNAPSHOT"
const ACTION_CAST_SKILL: String = "CAST_SKILL"
const ACTION_SHOP_BUY: String = "SHOP_BUY"
const ACTION_AUCTION_BUYOUT: String = "AUCTION_BUYOUT"
const ACTION_AUCTION_BID: String = "AUCTION_BID"
const ACTION_SHOP_SELL: String = "SHOP_SELL"
const ACTION_EXCHANGE_CURRENCY: String = "EXCHANGE_CURRENCY"
const ACTION_PULL_GACHA: String = "PULL_GACHA"
const ACTION_ACCEPT_BOUNTY: String = "ACCEPT_BOUNTY"
const ACTION_TRANSITION_QUEST: String = "TRANSITION_QUEST"
const ACTION_GET_QUESTS: String = "GET_QUESTS"
const ACTION_CRAFT_RECIPE: String = "CRAFT_RECIPE"
const ACTION_ENHANCE_EQUIPMENT: String = "ENHANCE_EQUIPMENT"
const ACTION_DISMANTLE_ITEM: String = "DISMANTLE_ITEM"
const ACTION_PUBLISH_GRIMOIRE: String = "PUBLISH_GRIMOIRE"
const ACTION_LEARN_GRIMOIRE: String = "LEARN_GRIMOIRE"
const ACTION_COMPILE_AST: String = "COMPILE_AST"
const ACTION_CLAIM_ROYALTIES: String = "CLAIM_ROYALTIES"
const ACTION_EVALUATE_ECOLOGY: String = "EVALUATE_ECOLOGY"
const ACTION_ADVANCE_MARCH: String = "ADVANCE_MARCH"

## 社交、系统存档与管理指令动作常量
const ACTION_SAVE_DRAFT: String = "SAVE_DRAFT"
const ACTION_SEND_MAIL: String = "SEND_MAIL"
const ACTION_CLAIM_MAIL: String = "CLAIM_MAIL"
const ACTION_CHECK_PERMISSION: String = "CHECK_PERMISSION"
const ACTION_MANAGE_MEMBER: String = "MANAGE_MEMBER"
const ACTION_CHECK_NAME: String = "CHECK_NAME"
const ACTION_REGISTER_NAME: String = "REGISTER_NAME"
const ACTION_PICKUP_ALL: String = "PICKUP_ALL"
const ACTION_APPLY_DISGUISE: String = "APPLY_DISGUISE"
const ACTION_SEARCH_ITEMS: String = "SEARCH_ITEMS"
const ACTION_SAVE_TO_SLOT: String = "SAVE_TO_SLOT"
const ACTION_EXPORT_SLOT: String = "EXPORT_SLOT"
const ACTION_REDEEM_CDKEY: String = "REDEEM_CDKEY"
const ACTION_EXECUTE_GM_COMMAND: String = "EXECUTE_GM_COMMAND"
