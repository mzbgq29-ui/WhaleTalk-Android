import { object,readModel,buildConfig } from './config';
import type { BigFishOptions,JsonObject,ModelConfigRequest } from './types';
/** Patch the form's own fields into the latest profile, preserving other live edits. */
export function applyModelFields(original:JsonObject,input:ModelConfigRequest):JsonObject{
 const current=readModel(original);
 return buildConfig(original,{
  ...current,owner:input.owner,endpoint:input.endpoint,model:input.model,key:input.key,customHeaders:input.customHeaders,
  options:{...current.options,vision:input.options.vision},
 });
}
export function applyRuleFields(original:JsonObject,input:{owner:string;friends:string;groups:string;options:BigFishOptions}):JsonObject{
 const built=buildConfig(original,{...readModel(original),...input},true);
 return {...original,admins_id:[input.owner],wake_prefix:built.wake_prefix,platform:built.platform,platform_settings:built.platform_settings,provider_settings:{...object(original.provider_settings),identifier:input.options.groupMemberIdentity,group_name_display:input.options.groupMemberIdentity}};
}
