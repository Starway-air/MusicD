// MusicDesk compatibility host; implemented from the public LX/Lyrico protocols.
const host=(op,...args)=>{const r=JSON.parse(__host(JSON.stringify({op,args})));if(r.error)throw Error(r.error);return r.value};
const console=new Proxy({},{get:()=>()=>{}});
const window=globalThis; window.addEventListener=()=>{};
class TextEncoder {encode(t){return new Uint8Array(host('encode',String(t)))}}
class TextDecoder {decode(b){return host('decode',Array.from(b||[]))}}
class Buffer extends Uint8Array {
 static from(v,encoding){return new Buffer(typeof v==='string'?host('buffer',v,encoding||'utf8'):Array.from(v||[]))}
 static alloc(n){if(n>8*1024*1024)throw Error('buffer limit');return new Buffer(n)}
 static concat(v){return new Buffer(v.flatMap(x=>Array.from(x)))}
 static isBuffer(v){return v instanceof Uint8Array}
 toString(enc='utf8'){return host('bufferString',Array.from(this),enc)}
 slice(a,b){return new Buffer(super.slice(a,b))}
}
const btoa=t=>Buffer.from(t,'binary').toString('base64'),atob=t=>Buffer.from(t,'base64').toString('binary');
class URLSearchParams {
 constructor(v=''){this.p=typeof v==='object'?Object.entries(v):String(v).replace(/^\?/,'').split('&').filter(Boolean).map(s=>{let i=s.indexOf('=');return [decodeURIComponent((i<0?s:s.slice(0,i)).replace(/\+/g,' ')),decodeURIComponent((i<0?'':s.slice(i+1)).replace(/\+/g,' '))]})}
 set(k,v){this.delete(k);this.p.push([k,String(v)])} append(k,v){this.p.push([k,String(v)])} get(k){return this.p.find(p=>p[0]===k)?.[1]??null} delete(k){this.p=this.p.filter(p=>p[0]!==k)} has(k){return this.p.some(p=>p[0]===k)} toString(){return this.p.map(([k,v])=>encodeURIComponent(k)+'='+encodeURIComponent(v)).join('&')} entries(){return this.p[Symbol.iterator]()} [Symbol.iterator](){return this.entries()}
}
class URL {constructor(v,base){let p=host('url',String(v),base||null);Object.assign(this,p);this.searchParams=new URLSearchParams(p.search)} toString(){return this.origin+this.pathname+(this.searchParams.toString()?'?'+this.searchParams.toString():'')+this.hash}}
let timerId=0;const timers=new Map();function setTimeout(fn,ms,...args){let id=++timerId;timers.set(id,()=>fn(...args));return id}function clearTimeout(id){timers.delete(id)}
const cache=new Map();const noop=()=>'';
const response=(method,url,body,options,binary=false)=>host('http',method,String(url),body,options||{},binary);
const Platform={
 app:{getInfo:()=>({name:'MusicDesk',versionName:'0.1',packageName:'MusicDesk',versionCode:1}),getUserAgent:()=> 'MusicDesk/0.1'},
 runtime:{getInfo:()=>({pluginApiVersion:5,hostApiVersion:4,engine:'QuickJS',supportedHostApis:[]})},
 i18n:{t:(key,...args)=>{let s=(__strings||{})[key]||key;args.forEach((v,i)=>{s=s.replaceAll('{'+i+'}',String(v)).replace('%s',String(v))});return s}},
 cache:{get:k=>{let r=cache.get(k);return r&&(!r.end||r.end>Date.now())?r.value:''},set:(k,v,ttl)=>{cache.set(k,{value:String(v??''),end:ttl>0?Date.now()+ttl:0});return ''},remove:k=>{cache.delete(k);return ''},clear:()=>cache.clear()},
 log:{debug:noop,warn:noop,error:noop},
 crypto:{md5:t=>host('md5',String(t)),aesEcbPkcs5EncryptBase64:(t,k)=>host('aes',t,k,'encrypt','base64'),aesEcbPkcs5EncryptHex:(t,k)=>host('aes',t,k,'encrypt','hex').toUpperCase(),aesEcbPkcs5DecryptBase64ToText:(t,k)=>host('aes',t,k,'decrypt','base64')},
 base64:{encodeText:t=>Buffer.from(t).toString('base64'),decodeText:t=>Buffer.from(t,'base64').toString(),decodeBytes:t=>Array.from(Buffer.from(t,'base64')),encodeBytes:t=>Buffer.from(t).toString('base64'),dropBytes:(t,n)=>Buffer.from(t,'base64').slice(n).toString('base64'),encodeUrlText:t=>Buffer.from(t).toString('base64url'),decodeUrlText:t=>Buffer.from(t,'base64url').toString(),encodeUrlBytes:t=>Buffer.from(t).toString('base64url'),decodeUrlBytes:t=>Array.from(Buffer.from(t,'base64url')),toUrl:t=>t.replace(/\+/g,'-').replace(/\//g,'_').replace(/=+$/,''),fromUrl:t=>{t=t.replace(/-/g,'+').replace(/_/g,'/');return t+'='.repeat((4-t.length%4)%4)}},
 bytes:{xor:(b,k)=>Array.from(b).map((v,i)=>k.length?(v^k[i%k.length])&255:v),xorBase64:(b,k)=>Buffer.from(Platform.bytes.xor(Buffer.from(b,'base64'),k)).toString('base64')},
 compression:{inflateBytesToText:b=>host('inflate',Array.from(b)),inflateBase64ToText:b=>host('inflate',Array.from(Buffer.from(b,'base64')))},
 http:{getText:(u,o)=>response('GET',u,null,o).body,postText:(u,b,o)=>response('POST',u,b,o).body,get:(u,o)=>response('GET',u,null,o),post:(u,b,o)=>response('POST',u,b,o),postBytes:(u,b,o)=>response('POST',u,b,o,true).bodyBase64,getBytes:(u,o)=>response('GET',u,null,o,true),postBytesResponse:(u,b,o)=>response('POST',u,b,o,true)},
 xml:{getRootAttributes:x=>host('xml','attrs',x,{}),findElements:(x,q)=>host('xml','find',x,q),removeElements:(x,q)=>host('xml','remove',x,q),replaceChildrenByAttr:(x,q)=>host('xml','replace',x,q)}
};
const app=Platform.app,runtime=Platform.runtime;
let __lxReady=null,__lxHandler=null;
const lx={EVENT_NAMES:{request:'request',inited:'inited',updateAlert:'updateAlert'},env:'desktop',version:'2.0.0',currentScriptInfo:__info,
 on:(event,fn)=>{if(event==='request')__lxHandler=fn;return Promise.resolve()},
 send:(event,data)=>{if(event==='inited')__lxReady=data;return Promise.resolve()},
 request:(url,options,callback)=>{let cancelled=false;Promise.resolve().then(()=>{if(cancelled)return;try{const r=response((options?.method||'GET').toUpperCase(),url,options?.body??(options?.form?new URLSearchParams(options.form).toString():null),{...options,contentType:options?.form?'application/x-www-form-urlencoded':options?.headers?.['Content-Type']});let body=r.body;try{body=JSON.parse(body)}catch{}callback(null,{statusCode:r.statusCode,statusMessage:'',headers:r.headers,body,raw:Buffer.from(r.body)},body)}catch(e){callback(e,null,null)}});return ()=>{cancelled=true}},
 utils:{buffer:{from:(...a)=>Buffer.from(...a),bufToString:(b,f)=>Buffer.from(b).toString(f)},crypto:{md5:t=>host('md5',typeof t==='string'?t:Array.from(t)),randomBytes:n=>Buffer.from(host('random',n)),aesEncrypt:(b,mode,key,iv)=>Buffer.from(host('lxAES',Array.from(b),mode,Array.from(key),Array.from(iv||[]))),rsaEncrypt:(b,key)=>Buffer.from(host('rsa',Array.from(b),key))},zlib:{inflate:async b=>Buffer.from(host('zlib','inflate',Array.from(b))),deflate:async b=>Buffer.from(host('zlib','deflate',Array.from(b)))}}
};
Object.assign(globalThis,{lx,Platform,app,runtime,console,Buffer,TextEncoder,TextDecoder,URL,URLSearchParams,setTimeout,clearTimeout,btoa,atob,window});
async function __run(){
 try {
  // Drain finite initialization timers; scripts have no persistent background event loop.
  await Promise.resolve();
  let value;
  if(__kind==='Lx'){
   for(let i=0;!__lxReady&&i<512;i++){if(timers.size){let [id,fn]=timers.entries().next().value;timers.delete(id);fn()}await Promise.resolve()}
   if(!__lxReady||__lxReady.status===false)throw Error('LX initialization failed');
   if(__method==='inspect')value=__lxReady;
   else {if(!__lxHandler)throw Error('LX handler missing');value=await __lxHandler({source:__arg.source,action:__arg.action||'musicUrl',info:__arg.info})}
  }else if(__method==='inspect')value={ok:true};
  else {let fn=globalThis[__method];if(typeof fn!=='function')throw Error('Unsupported capability');value=await fn(__arg)}
  __result=JSON.stringify({value:value??null});
 }catch(e){__result=JSON.stringify({error:String(e?.message||e)})}
}
