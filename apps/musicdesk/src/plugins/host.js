// MusicDesk compatibility host; implemented from the public LX/Lyrico protocols.
(() => {
const hostBridge = globalThis.__host;
const host=(op,...args)=>{const r=JSON.parse(hostBridge(JSON.stringify({op,args})));if(r.error)throw Error(r.error);return r.value};
const { __kind: kind, __method: method, __arg: argument, __info: info, __strings: strings } = globalThis;
const isModule = kind === 'Lyrico' && info.isModule === true;
const config = argument?.config ?? {};
info.config = config;
const foliumRegisteredSources = new Map();
const foliumPageStores = new Map();
const folium = Object.freeze({
 sources: Object.freeze({
  register(definition) {
   if (!definition || typeof definition.id !== 'string' || !definition.capabilities) throw Error('invalid Folium source definition');
   if (!Array.isArray(globalThis.__foliumDeclaredSources) || !globalThis.__foliumDeclaredSources.some(source=>source.id===definition.id)) throw Error('Folium source id is not declared in mod.json');
   if (foliumRegisteredSources.has(definition.id)) throw Error('Folium source id registered more than once');
   foliumRegisteredSources.set(definition.id, definition);
   return Object.freeze({ id:`folium.${info.moduleId||info.name}.${definition.id}`, unregister(){foliumRegisteredSources.delete(definition.id)}, changed(){}, notify(){} });
  },
  supports(id, version) { return version===1 && ['search','songs','playback.audio','lyrics'].includes(id); },
  error(code, message) { const error=Error(String(message)); error.code=code; return error; },
  pageStore(id) {
   let store=foliumPageStores.get(id);
   if (!store) { const values=new Map(); store=Object.freeze({get:key=>values.get(key)??null,set:(key,value)=>value==null?values.delete(key):values.set(key,String(value)),delete:key=>values.delete(key)}); foliumPageStores.set(id,store); }
   return store;
  }
 }),
 i18n: Object.freeze({key:(i18nKey,params)=>({i18nKey,params}),text:key=>strings?.[key]??''})
});
let __foliumReady = false, __foliumInitStarted = false, __foliumInitError = null;
globalThis.__activateFoliumSource = fn => {
 __foliumInitStarted = true;
 Promise.resolve()
  .then(() => fn(folium))
  .then(
   () => { __foliumReady = true; },
   err => { __foliumInitError = String(err?.message || err); }
  );
};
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
let timerId = 0;
let timerClock = 0;
const timers = new Map();
function scheduleTimer(callback, delay, repeat, args) {
 const id = ++timerId;
 const duration = Math.max(1, Math.min(Number(delay) || 0, 2147483647));
 if (typeof callback === 'function' && timers.size < 512) {
  timers.set(id, { due: timerClock + duration, duration, repeat, callback, args });
 }
 return id;
}
function setTimeout(callback, delay, ...args) { return scheduleTimer(callback, delay, false, args); }
function setInterval(callback, delay, ...args) { return scheduleTimer(callback, delay, true, args); }
function clearTimeout(id) { timers.delete(id); }
function runTimer() {
 let next;
 for (const entry of timers) {
  if (!next || entry[1].due < next[1].due) next = entry;
 }
 if (!next) return false;
 const [id, timer] = next;
 timerClock = timer.due;
 if (timer.repeat) timer.due += timer.duration;
 else timers.delete(id);
 timer.callback(...timer.args);
 return true;
}
const cache=new Map();const noop=()=>'';
const response=(method,url,body,options,binary=false)=>host('http',method,String(url),body,options||{},binary);
const fetch=(url,options={})=>Promise.resolve().then(()=>{
 const result=response(String(options.method||'GET').toUpperCase(),url,options.body??null,options);
 const headers=Object.freeze({get:name=>result.headers?.[String(name).toLowerCase()]??null,forEach:callback=>Object.entries(result.headers||{}).forEach(([key,value])=>callback(value,key))});
 const bytes=Buffer.from(result.bodyBase64||'','base64');
 return Object.freeze({ok:result.status>=200&&result.status<300,status:result.status,statusText:result.statusMessage,headers,
  text:async()=>result.body,json:async()=>JSON.parse(result.body),arrayBuffer:async()=>bytes.buffer.slice(bytes.byteOffset,bytes.byteOffset+bytes.byteLength),
 });
});
const platformResponse = kind!=='Lyrico' ? response : (method,url,body,options,binary=false)=>{
 const result=host('lyricoHttp',method,String(url),body,options||{},binary);
 // Header keys are case insensitive. Keep one enumerable name per header.
 result.headers=new Proxy(result.headers,{get:(all,name)=>typeof name==='string'
   ? all[name.toLowerCase()] : all[name]});
 return result;
};
const Platform={
 app:{getInfo:()=>({name:'MusicDesk',versionName:info.appVersion,packageName:'MusicDesk',versionCode:1}),getUserAgent:()=> 'MusicDesk/'+info.appVersion},
 runtime:{getInfo:()=>({pluginApiVersion:info.pluginApi,hostApiVersion:info.hostApi,engine:'quickjs',engineVersion:null,
  supportedScriptTypes:['script','module'],supportedHostApis:[...supportedHostApis]})},
 i18n:{getLocale:()=>info.locale||'und',t:translate},
 cache:{get:k=>{let r=cache.get(k);return r&&(!r.end||r.end>Date.now())?r.value:''},set:(k,v,ttl)=>{cache.set(k,{value:String(v??''),end:ttl>0?Date.now()+ttl:0});return ''},remove:k=>{cache.delete(k);return ''},clear:()=>cache.clear()},
 log:{debug:noop,warn:noop,error:noop},
 crypto:{md5:t=>host('md5',String(t)),aesEcbPkcs5EncryptBase64:(t,k)=>host('aes',t,k,'encrypt','base64'),aesEcbPkcs5EncryptHex:(t,k)=>host('aes',t,k,'encrypt','hex').toUpperCase(),aesEcbPkcs5DecryptBase64ToText:(t,k)=>host('aes',t,k,'decrypt','base64')},
 base64:{encodeText:t=>Buffer.from(t).toString('base64'),decodeText:t=>Buffer.from(t,'base64').toString(),decodeBytes:t=>Array.from(Buffer.from(t,'base64')),encodeBytes:t=>Buffer.from(t).toString('base64'),dropBytes:(t,n)=>Buffer.from(t,'base64').slice(n).toString('base64'),encodeUrlText:t=>Buffer.from(t).toString('base64url'),decodeUrlText:t=>Buffer.from(t,'base64url').toString(),encodeUrlBytes:t=>Buffer.from(t).toString('base64url'),decodeUrlBytes:t=>Array.from(Buffer.from(t,'base64url')),toUrl:t=>t.replace(/\+/g,'-').replace(/\//g,'_').replace(/=+$/,''),fromUrl:t=>{t=t.replace(/-/g,'+').replace(/_/g,'/');return t+'='.repeat((4-t.length%4)%4)}},
 bytes:{xor:(b,k)=>Array.from(b).map((v,i)=>k.length?(v^k[i%k.length])&255:v),xorBase64:(b,k)=>Buffer.from(Platform.bytes.xor(Buffer.from(b,'base64'),k)).toString('base64')},
 compression:{inflateBytesToText:b=>host('inflate',Array.from(b)),inflateBase64ToText:b=>host('inflate',Array.from(Buffer.from(b,'base64')))},
 http:{getText:(u,o)=>platformResponse('GET',u,null,o).body,postText:(u,b,o)=>platformResponse('POST',u,b,o).body,get:(u,o)=>platformResponse('GET',u,null,o),post:(u,b,o)=>platformResponse('POST',u,b,o),postBytes:(u,b,o)=>platformResponse('POST',u,b,o,true).bodyBase64,getBytes:(u,o)=>platformResponse('GET',u,null,o,true),postBytesResponse:(u,b,o)=>platformResponse('POST',u,b,o,true)},
 xml:{getRootAttributes:x=>host('xml','attrs',x,{}),findElements:(x,q)=>host('xml','find',x,q),removeElements:(x,q)=>host('xml','remove',x,q),replaceChildrenByAttr:(x,q)=>host('xml','replace',x,q)}
};
function translate(key,...args) {
 const s=Object.prototype.hasOwnProperty.call(strings||{},key)?strings[key]:null;
 if (typeof s!=='string') throw Error('Missing translation: '+key);
 if (args.length>64) throw Error('Too many translation arguments');
 const used=new Set();
 const result=s.replace(/%%|%(?:(\d+)\$)?([sd])|\{(\d+)\}/g,(token,position,type,legacy)=>{
  if (token==='%%') return '%';
  const index=legacy!==undefined?Number(legacy):position?Number(position)-1:0;
  if (index<0 || index>=args.length || (type==='d' && !Number.isSafeInteger(args[index]))
      || (type==='s' && typeof args[index]!=='string') || (args.length>1 && !position && legacy===undefined))
   throw Error('Invalid translation argument: '+key);
  used.add(index);
  return String(args[index]);
 });
 if (used.size!==args.length) throw Error('Translation argument count mismatch: '+key);
 return result;
}
if (kind==='Lyrico') {
 Platform.runtime.sleep=ms=>host('sleep',ms);
 Platform.cache={
  get:key=>host('lyricoCache','get',String(key)),
  set:(key,value,ttl)=>host('lyricoCache','set',String(key),String(value??''),Math.max(0,Math.trunc(ttl||0))),
  remove:key=>host('lyricoCache','remove',String(key)),
  clear:()=>host('lyricoCache','clear')
 };
 if (!isModule) {
  const included=new Set(info.includes||[]);
  globalThis.include=path=>{if(!included.has(path))throw Error('Script not in includeDirs')};
 }
}
const supportedHostApis=Object.entries(Platform).flatMap(([group,methods])=>
 Object.keys(methods).map(name=>group+'.'+name));
supportedHostApis.push('app.info','app.userAgent','runtime.info');
const app=Platform.app,runtime=Platform.runtime;
let __lxReady=null,__lxHandler=null;
function lxRequest(url, options, callback) {
 if (typeof options === 'function') { callback = options; options = {}; }
 options ||= {};
 let cancelled = false;
 Promise.resolve().then(() => {
  if (cancelled) return;
  let result;
  try {
   const headers = Object.fromEntries(Object.entries(options.headers || {}).map(([key, value]) => [key.toLowerCase(), value]));
   let body = options.body ?? null;
   if (options.form) {
    body = new URLSearchParams(options.form).toString();
    headers['content-type'] ||= 'application/x-www-form-urlencoded';
   } else if (body instanceof Uint8Array) {
    body = Array.from(body);
   } else if (body && typeof body === 'object') {
    body = JSON.stringify(body);
    headers['content-type'] ||= 'application/json';
   }
   const reply = response(String(options.method || 'GET').toUpperCase(), url, body, { ...options, headers });
   let parsed = reply.body;
   if ((options.responseType || options.encoding) === 'arraybuffer') {
    parsed = Buffer.from(reply.bodyBase64, 'base64');
   } else {
    try { parsed = JSON.parse(parsed); } catch {}
   }
   result = { statusCode: reply.statusCode, statusMessage: reply.statusMessage, headers: reply.headers,
    body: parsed, raw: Buffer.from(reply.bodyBase64, 'base64') };
  } catch (error) { callback(error, null, null); return; }
  callback(null, result, result.body);
 });
 return () => { cancelled = true; };
}
const lx={EVENT_NAMES:{request:'request',inited:'inited',updateAlert:'updateAlert'},env:'desktop',version:'2.0.0',currentScriptInfo:info,
 on:(event,fn)=>{if(event==='request')__lxHandler=fn;return Promise.resolve()},
 send:(event,data)=>{if(event==='inited')__lxReady=data;return Promise.resolve()},
 request: lxRequest,
 utils:{buffer:{from:(...a)=>Buffer.from(...a),bufToString:(b,f)=>Buffer.from(b).toString(f)},crypto:{md5:t=>host('md5',typeof t==='string'?t:Array.from(t)),randomBytes:n=>Buffer.from(host('random',n)),aesEncrypt:(b,mode,key,iv)=>Buffer.from(host('lxAES',Array.from(b),mode,Array.from(key),Array.from(iv||[]),true)),aesDecrypt:(b,mode,key,iv)=>Buffer.from(host('lxAES',Array.from(b),mode,Array.from(key),Array.from(iv||[]),false)),rsaEncrypt:(b,key)=>Buffer.from(host('rsa',Array.from(b),key))},zlib:{inflate:async b=>Buffer.from(host('zlib','inflate',Array.from(b))),deflate:async b=>Buffer.from(host('zlib','deflate',Array.from(b)))}}
};
const process = Object.freeze({ env: Object.freeze({}), platform: 'win32', versions: Object.freeze({}) });
Object.assign(globalThis,{lx,Platform,app,runtime,console,Buffer,TextEncoder,TextDecoder,URL,URLSearchParams,setTimeout,clearTimeout,setInterval,clearInterval:clearTimeout,btoa,atob,fetch,window,global:globalThis,self:globalThis,process,__config:config,folium});
if (isModule) {
 // Host API 5 drives only QuickJS jobs. Legacy timer emulation is for other formats.
 for (const k of ['setTimeout','clearTimeout','setInterval','clearInterval']) delete globalThis[k];
}
// Script callbacks may be global function declarations or top-level const bindings.
// Resolve them after the script has been evaluated, without evaluating a name as code.
function lyricoCallback(name) {
 if (isModule) return globalThis.__lyricoCallback;
 if (name==='searchSongs' && typeof searchSongs==='function') return searchSongs;
 if (name==='getLyrics' && typeof getLyrics==='function') return getLyrics;
 if (name==='searchCovers' && typeof searchCovers==='function') return searchCovers;
 return undefined;
}
let started = false;
async function run() {
 try {
  let value;
  if(kind==='Lx'){
   if(!__lxReady||__lxReady.status===false)throw Error('LX initialization failed');
   if(method==='inspect')value=__lxReady;
   else {if(!__lxHandler)throw Error('LX handler missing');value=await __lxHandler({source:argument.source,action:argument.action||method,info:argument.info})}
  }else if(kind==='FoliumSource'){
   const source=foliumRegisteredSources.get(argument?.sourceId);
   if(method==='inspect')value={ok:true,registered:[...foliumRegisteredSources.keys()],audioQualityLevels:source?.capabilities?.['playback.audio@1']?.audioQualityLevels??[]};
   else {
    const fn=source?.capabilities?.[argument?.capability]?.[method];
    if(typeof fn!=='function')throw Error(`Folium capability method unavailable: ${method}`);
    value=await fn(...(Array.isArray(argument?.args)?argument.args:[]));
   }
  }else if(method==='inspect'){
   if(kind==='Lyrico' && !isModule){
    for(const name of info.capabilities)
     if(!lyricoCallback(name))throw Error('Missing Lyrico callback: '+name);
   }
   value={ok:true};
  }else {
   const fn=kind==='Lyrico'?lyricoCallback(method):globalThis[method];
   if(typeof fn!=='function')throw Error('Unsupported capability');
   value=await fn(argument);
  }
  __result=JSON.stringify({value:value??null});
 }catch(e){__result=JSON.stringify({error:String(e?.message||e)+(isModule&&e?.stack?' '+e.stack:'')})}
}
Object.defineProperty(globalThis, '__run', { value: () => {
 if (kind === 'FoliumSource') {
  if (__foliumInitError) {
   __result = JSON.stringify({ error: __foliumInitError });
   return true;
  }
  if (__foliumInitStarted && !__foliumReady) {
   return runTimer();
  }
 }
 if (!started && (kind !== 'Lx' || __lxReady)) {
  started = true;
  run();
  return true;
 }
 return runTimer();
} });
})();
