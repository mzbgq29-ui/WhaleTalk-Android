import { api } from './bridge';
import { array,object,parseHeaders,string } from './config';
import type { JsonObject } from './types';
function normalizedEndpoint(base:string){const url=new URL(base.trim().replace(/\/$/u,'').replace(/\/chat\/completions$/u,''));if(url.protocol!=='https:'||url.username||url.password||url.search||url.hash)throw new Error('请填写不带账号或查询参数的 HTTPS 地址');return url.href.replace(/\/$/u,'');}
/** Use AstrBot's native network path: WebView CSP intentionally permits IPC only. */
async function withTestProvider<T>(endpoint:string,model:string,key:string,headers:string,task:(id:string)=>Promise<T>,provider?:JsonObject):Promise<T>{
 const id=`whaletalk-test-${crypto.randomUUID()}`;
 const config:JsonObject=provider?{...provider,id,enable:true}:{id,enable:true,type:'openai_chat_completion',provider:'openai',provider_type:'chat_completion',api_base:normalizedEndpoint(endpoint),model:model||'model-discovery',key:[key],custom_headers:Object.fromEntries(parseHeaders(headers)),timeout:35};
 if(!provider&&!key)throw new Error('请先填写此服务商的 API Key');
 let result:T|undefined,failure:unknown,failed=false;
 try{await api.studio_bot_request('POST','/api/config/provider/new',config);result=await task(id);}catch(error){failure=error;failed=true;}
 // Creation can persist a provider before returning an error, so always try cleanup.
 try{await api.studio_bot_request('POST','/api/config/provider/delete',{id});}catch{const cleanup=`临时测试模型 ${id} 未能清理，请在模型库删除后重试`;throw new Error(failed?`${failure instanceof Error?failure.message:String(failure)}；${cleanup}`:cleanup);}
 if(failed)throw failure;return result as T;
}
export async function discoverModels(endpoint:string,key:string,headers:string,provider?:JsonObject):Promise<string[]>{
 return withTestProvider(endpoint,'',key,headers,async id=>{const value=await api.studio_bot_request('GET',`/api/config/provider/model_list?${new URLSearchParams({provider_id:id})}`);const models=array(object(value).models??value);return models.map(v=>typeof v==='string'?v:string(object(v).id)).filter(Boolean).sort();},provider);
}
export async function testModelConnection(endpoint:string,model:string,key:string,headers:string){
 return withTestProvider(endpoint,model,key,headers,async id=>{const value=object(await api.studio_bot_request('GET',`/api/config/provider/check_one?${new URLSearchParams({id})}`));if(value.status!=='available')throw new Error(string(value.error,'模型连接测试未通过'));});
}
