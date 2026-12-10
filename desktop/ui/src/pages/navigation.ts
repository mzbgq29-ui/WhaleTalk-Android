import { Activity, SlidersHorizontal, Rocket, ShieldCheck, BookOpen, Sparkles, Users, Heart, Puzzle, Library, Radio, Mail, CalendarClock, ChartNoAxesCombined, Wrench, Bot, Cloud, KeyRound, DatabaseBackup, ScrollText, Paintbrush, HardDrive, Info, FileText, Download, MessageSquare, History, Laptop, TerminalSquare, Network, type LucideIcon } from 'lucide-react';
import type { Workspace } from '../state/AppContext';
export interface NavItem { id: string; label: string; Icon: LucideIcon; badge?: string; group?: string }
export const homeNav: NavItem[] = [
  { id: 'overview', label: '服务工作台', Icon: Activity }, { id: 'services', label: '运行详情', Icon: SlidersHorizontal }, { id: 'setup', label: '初次设置', Icon: Rocket }, { id: 'diagnostics', label: '快速排障', Icon: ShieldCheck }, { id: 'guide', label: '使用指南', Icon: BookOpen },
];
export const characterNav: NavItem[] = [
  { id: 'tavern', label: '酒馆角色仓库', Icon: Sparkles, badge: '11' }, { id: 'personas', label: 'AstrBot 人设', Icon: Users }, { id: 'companions', label: '陪伴增强', Icon: Heart },
];
export const extensionNav: NavItem[] = [
  { id: 'plugins', label: '已安装插件', Icon: Puzzle }, { id: 'market', label: '社区插件市场', Icon: Download }, { id: 'skills', label: '工具与技能', Icon: Wrench, group: '能力与配置' }, { id: 'engine', label: '引擎配置 Profiles', Icon: Bot }, {id:'extensions',label:'扩展服务',Icon:Network},
];
export const knowledgeNav: NavItem[] = [{ id: 'knowledge', label: '全部知识库', Icon: Library }];
export const discoverNav: NavItem[] = [
  { id: 'discover', label: '鱼鱼热门发现', Icon: Radio }, { id: 'letters', label: '鱼鱼来信', Icon: Mail }, { id: 'tasks', label: '定时任务', Icon: CalendarClock, group: '任务与统计' }, { id: 'usage', label: '用量统计', Icon: ChartNoAxesCombined },
];
export const rulesNav: NavItem[] = [{id:'rules',label:'回复规则与试算',Icon:ShieldCheck}];
export const logsNav: NavItem[] = [{id:'logs',label:'实时日志与诊断',Icon:ScrollText},{id:'terminal',label:'高级诊断',Icon:TerminalSquare}];
export const backupNav: NavItem[] = [{id:'backup',label:'备份与恢复',Icon:DatabaseBackup}];
export const settingsNav: NavItem[] = [
  { id: 'model', label: '云端模型', Icon: Cloud }, { id: 'providers', label: '模型库 Providers', Icon: Library }, { id: 'qq', label: 'QQ 登录与托管', Icon: KeyRound }, { id: 'account', label: '本机管理账号', Icon: ShieldCheck },
  { id: 'appearance', label: '外观与桌面集成', Icon: Paintbrush, group: '桌面偏好' }, { id: 'storage', label: '存储空间', Icon: HardDrive }, { id: 'background', label: '后台运行', Icon: Laptop },
  { id: 'about', label: '关于鲸语', Icon: Info, group: '鲸语' }, { id: 'licenses', label: '开源许可', Icon: FileText },
];
export const toolsNav: NavItem[] = [...characterNav,...extensionNav,...knowledgeNav,...discoverNav];
export const railItems: { id: Workspace; label: string; Icon: LucideIcon; section: string }[] = [
  {id:'home',label:'运行',Icon:Activity,section:'overview'}, {id:'chat',label:'对话',Icon:MessageSquare,section:'overview'},
  {id:'characters',label:'角色',Icon:Sparkles,section:'tavern'}, {id:'extensions',label:'扩展',Icon:Puzzle,section:'plugins'},
  {id:'knowledge',label:'知识库',Icon:Library,section:'knowledge'}, {id:'discover',label:'发现',Icon:Radio,section:'discover'},
  {id:'rules',label:'规则',Icon:ShieldCheck,section:'rules'}, {id:'logs',label:'日志',Icon:ScrollText,section:'logs'},
  {id:'backup',label:'备份',Icon:DatabaseBackup,section:'backup'}, {id:'settings',label:'设置',Icon:SlidersHorizontal,section:'model'},
];
export const navigation: Record<Workspace,NavItem[]> = {home:homeNav,chat:[{id:'overview',label:'即时对话',Icon:MessageSquare},{id:'history',label:'历史记录',Icon:History},{id:'sessions',label:'会话管理',Icon:Users}],characters:characterNav,extensions:extensionNav,knowledge:knowledgeNav,discover:discoverNav,rules:rulesNav,logs:logsNav,backup:backupNav,settings:settingsNav,tools:toolsNav};
