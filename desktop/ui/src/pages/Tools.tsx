import { ArrowRight, Blocks, FileCode2, Puzzle, Settings2 } from 'lucide-react';
import { useApp } from '../state/AppContext';
import { PageHeader, SectionTitle } from '../components/ui';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { Capabilities, Engine, Plugins } from './Extensions';
import { Knowledge } from './Knowledge';
import { Fish, Tasks, Usage } from './Discover';

function ExtensionServices() {
  const {runtime,navigate}=useApp();
  const entries=[
    {title:'插件服务',description:'查看实际加载状态，启停插件、编辑参数，或从 GitHub / ZIP 安装。',detail:'已安装插件',section:'plugins',Icon:Puzzle},
    {title:'MCP 服务',description:'新增和编辑服务连接，测试连通性，按需启用模型可调用的工具。',detail:'工具与技能 → MCP 服务',section:'skills',Icon:Blocks},
    {title:'技能包',description:'导入本机技能 ZIP，管理技能开关与删除，查看可用模型工具。',detail:'工具与技能 → 技能',section:'skills',Icon:FileCode2},
    {title:'配置 Profiles',description:'复制、重命名和编辑完整引擎配置，为不同会话独立绑定能力。',detail:'引擎配置',section:'engine',Icon:Settings2},
  ];
  return <div className="page"><PageHeader title="扩展服务" description="管理当前 AstrBot 引擎提供的扩展能力" actions={<LiquidOutlinedButton small onClick={()=>navigate('extensions','market')}>社区插件市场</LiquidOutlinedButton>}/><div className="page-body stack"><LiquidPanel><SectionTitle title="本机引擎"><span className={`badge ${runtime?.astrbot.ready?'green':''}`}>{runtime?.astrbot.ready?'AstrBot 已就绪':runtime?.astrbot.running?'AstrBot 启动中':'AstrBot 未启动'}</span></SectionTitle><div className="row between wrap"><p className="muted">插件、MCP、技能与 Profile 由当前 AstrBot 实际管理，配置在鲸语内完成。</p><button className="text-button" onClick={()=>navigate('home','services')}>运行详情 <ArrowRight size={13}/></button></div></LiquidPanel><div className="grid-2">{entries.map(({title,description,detail,section,Icon})=><button type="button" key={title} className="liquid-panel tool-card" onClick={()=>navigate('extensions',section)}><span className="tool-icon"><Icon size={19}/></span><h3>{title}</h3><p>{description}</p><div className="row between" style={{marginTop:12}}><span className="field-hint">{detail}</span><ArrowRight size={14} className="primary-text"/></div></button>)}</div></div></div>;
}

export function Tools() {
  const {workspace,section}=useApp();
  if(workspace==='knowledge'||section==='knowledge')return <Knowledge/>;
  if(workspace==='discover') {
    if(section==='tasks')return <Tasks/>;
    if(section==='usage')return <Usage/>;
    return <Fish letters={section==='letters'}/>;
  }
  if(section==='tasks')return <Tasks/>;
  if(section==='usage')return <Usage/>;
  if(section==='discover'||section==='letters')return <Fish letters={section==='letters'}/>;
  if(section==='extensions')return <ExtensionServices/>;
  if(section==='engine')return <Engine/>;
  if(section==='skills')return <Capabilities/>;
  return <Plugins market={section==='market'}/>;
}
