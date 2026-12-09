import { Activity, SlidersHorizontal, Rocket, ShieldCheck, BookOpen, Sparkles, Users, Heart, Puzzle, Library, Radio, Mail, CalendarClock, ChartNoAxesCombined, Wrench, Bot, Cloud, KeyRound, DatabaseBackup, ScrollText, Paintbrush, HardDrive, Info, FileText, Grid2X2, Download, LifeBuoy } from 'lucide-react';
export const homeNav = [
  { id: 'overview', label: '运行概览', Icon: Activity }, { id: 'services', label: '运行详情', Icon: SlidersHorizontal }, { id: 'setup', label: '初次设置', Icon: Rocket }, { id: 'diagnostics', label: '快速排障', Icon: ShieldCheck }, { id: 'guide', label: '使用指南', Icon: BookOpen },
];
export const toolsNav = [
  { id: 'overview', label: '全部工具', Icon: Grid2X2 }, { id: 'tavern', label: '酒馆角色仓库', Icon: Sparkles, badge: '11' }, { id: 'personas', label: '人设管理', Icon: Users }, { id: 'companions', label: '陪伴增强', Icon: Heart }, { id: 'rules', label: '回复规则', Icon: ShieldCheck },
  { id: 'plugins', label: '插件管理', Icon: Puzzle }, { id: 'market', label: '发现插件', Icon: Download }, { id: 'knowledge', label: '知识库', Icon: Library }, { id: 'discover', label: '鱼鱼热门发现', Icon: Radio }, { id: 'letters', label: '鱼鱼来信', Icon: Mail }, { id: 'tasks', label: '定时任务', Icon: CalendarClock }, { id: 'usage', label: '用量统计', Icon: ChartNoAxesCombined }, { id: 'skills', label: '工具与技能', Icon: Wrench }, { id: 'engine', label: '引擎设置', Icon: Bot },
];
export const settingsNav = [
  { id: 'overview', label: '设置概览', Icon: Grid2X2 }, { id: 'model', label: '云端模型', Icon: Cloud }, { id: 'providers', label: '模型库', Icon: Library }, { id: 'qq', label: 'QQ 登录与托管', Icon: KeyRound }, { id: 'backup', label: '备份与恢复', Icon: DatabaseBackup }, { id: 'logs', label: '运行日志与诊断', Icon: ScrollText }, { id: 'appearance', label: '外观与桌面集成', Icon: Paintbrush }, { id: 'storage', label: '存储空间', Icon: HardDrive }, { id: 'account', label: '本机管理账号', Icon: ShieldCheck }, { id: 'about', label: '关于鲸语与更新', Icon: Info }, { id: 'licenses', label: '开源许可', Icon: FileText }, { id: 'support', label: '连接与排障', Icon: LifeBuoy },
];
