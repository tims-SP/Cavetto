let tag;
export async function initialize(data){await Promise.resolve();tag=data.tag}
export async function resolve(specifier, context, nextResolve){return nextResolve(specifier,context)}
export async function load(url, context, nextLoad){
  const result=await nextLoad(url,context);
  if(url!=="virtual:answer")return result;
  const data=JSON.parse(result.source);
  return {...result,source:JSON.stringify({...data,tag,type:context.importAttributes.type})};
}
