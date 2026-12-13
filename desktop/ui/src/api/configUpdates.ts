import { array,object,readModel,buildConfig } from './config';
import type { BigFishOptions,JsonObject,ModelConfigRequest } from './types';
/** Patch the form's own fields into the latest profile, preserving other live edits. */
export function applyModelFields(original:JsonObject,input:ModelConfigRequest):JsonObject{
 const current=readModel(original);
 const result=buildConfig(original,{
  ...current,owner:input.owner,endpoint:input.endpoint,model:input.model,key:input.key,customHeaders:input.customHeaders,
  options:{...current.options,vision:input.options.vision},
 });
 if(original.platform_settings && (current.owner || !input.owner.trim())) {
  const settings=object(original.platform_settings);
  result.platform_settings=settings;
  if(current.owner!==input.owner.trim()) {
   const id=array(result.platform).map(object).find(p=>p.type==='aiocqhttp'&&(p.id==='qq'||p.id==='napcat'))?.id ?? 'qq';
   const prefix=String(id)+':FriendMessage:';
   result.platform_settings={...settings,id_whitelist:[...new Set([...array(settings.id_whitelist).filter(x=>x!==prefix+current.owner),prefix+input.owner.trim()])]};
  }
 }
 if(original.wake_prefix)result.wake_prefix=original.wake_prefix;
 return result;
}
export function applyRuleFields(original:JsonObject,input:{owner:string;friends:string;groups:string;options:BigFishOptions}):JsonObject{
 if (!input.owner.trim()) throw new Error('请先在云端模型中绑定主人 QQ');
 const built=buildConfig(original,{...readModel(original),...input},true);
 return {...original,admins_id:[input.owner,...array(original.admins_id).filter(id=>String(id)!==readModel(original).owner && String(id)!==input.owner)],wake_prefix:built.wake_prefix,platform:built.platform,platform_settings:built.platform_settings,provider_settings:{...object(original.provider_settings),identifier:input.options.groupMemberIdentity,group_name_display:input.options.groupMemberIdentity}};
}
