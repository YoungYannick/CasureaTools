
(()=>{
const storageKey="casurea.file-share.theme";
const root=document.documentElement;
const systemDark=window.matchMedia("(prefers-color-scheme: dark)");
let preferences={theme:"system",pureBlack:true};
try{
const saved=JSON.parse(localStorage.getItem(storageKey)||"null");
if(saved&&["system","light","dark"].includes(saved.theme))preferences.theme=saved.theme;
if(saved&&typeof saved.pureBlack==="boolean")preferences.pureBlack=saved.pureBlack;
}catch(_){}
function isDark(){return preferences.theme==="dark"||(preferences.theme==="system"&&systemDark.matches)}
function applyTheme(){
root.dataset.theme=isDark()?(preferences.pureBlack?"black":"dark"):"light";
const select=document.getElementById("theme-select");
const pureBlack=document.getElementById("pure-black");
if(select)select.value=preferences.theme;
if(pureBlack)pureBlack.checked=preferences.pureBlack;
}
function saveTheme(){
try{localStorage.setItem(storageKey,JSON.stringify(preferences))}catch(_){}
applyTheme();
}
applyTheme();
function bindTheme(){
const select=document.getElementById("theme-select");
const pureBlack=document.getElementById("pure-black");
select.addEventListener("change",()=>{preferences.theme=select.value;saveTheme()});
pureBlack.addEventListener("change",()=>{preferences.pureBlack=pureBlack.checked;saveTheme()});
const onSystemTheme=()=>{if(preferences.theme==="system")applyTheme()};
if(systemDark.addEventListener)systemDark.addEventListener("change",onSystemTheme);
else systemDark.addListener(onSystemTheme);
applyTheme();
}
const visitorName="casurea_visitor";
let visitorMemory="";
function freshVisitor(){return crypto.randomUUID?crypto.randomUUID():Array.from(crypto.getRandomValues(new Uint8Array(16)),b=>b.toString(16).padStart(2,"0")).join("")}
function readVisitor(){try{const hit=document.cookie.split(";").map(v=>v.trim()).find(v=>v.startsWith(visitorName+"="));return hit?decodeURIComponent(hit.slice(visitorName.length+1)):""}catch(_){return ""}}
function visitorId(){let value=readVisitor();if(!value){value=visitorMemory||freshVisitor();visitorMemory=value;try{document.cookie=visitorName+"="+encodeURIComponent(value)+"; Path=/; SameSite=Lax"}catch(_){}}return value}
function heartbeat(){fetch("/api/heartbeat?id="+encodeURIComponent(visitorId()),{cache:"no-store",credentials:"same-origin"}).catch(()=>{})}
function targetUrl(value){
let url;
try{url=new URL(value,location.href)}catch(_){return null}
if(url.origin!==location.origin)return null;
if(url.pathname!=="/"&&!url.pathname.startsWith("/view/"))return null;
return url;
}
let activeRequest=null;
let requestSerial=0;
function requestText(panel,message){
panel.className="panel";
const empty=document.createElement("div");
empty.className="empty";
const paragraph=document.createElement("p");
paragraph.textContent=message;
empty.append(paragraph);
panel.append(empty);
return panel;
}
async function navigate(destination,restoreScroll){
const url=targetUrl(destination);
if(!url){location.assign(destination);return}
if(activeRequest)activeRequest.abort();
activeRequest=new AbortController();
const serial=++requestSerial;
const app=document.getElementById("app");
const summary=document.getElementById("page-summary");
root.classList.add("is-loading");
app.classList.add("is-refreshing");
app.setAttribute("aria-busy","true");
try{
const response=await fetch("/api/page?path="+encodeURIComponent(url.pathname+url.search),{signal:activeRequest.signal,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json"}});
if(!response.ok)throw new Error("page");
const page=await response.json();
if(serial!==requestSerial)return;
const previous=uploadPanel();
app.innerHTML=page.content;
const panel=uploadPanel();
if(panel){
const destination=panel.dataset.uploadUrl;
const retained=activeUploads.get(destination)?.panel||previous;
if(retained&&retained.dataset.uploadUrl===destination)panel.replaceWith(retained);
}
summary.textContent=page.summary||"";
document.title=page.title+" · Casurea Tools";
}catch(error){
if(error&&error.name==="AbortError")return;
if(serial!==requestSerial)return;
app.replaceChildren(requestText(document.createElement("section"),document.body.dataset.loadFailed||""));
summary.textContent="";
document.title="Casurea Tools";
}finally{
if(serial===requestSerial){
activeRequest=null;
root.classList.remove("is-loading");
app.classList.remove("is-refreshing");
app.classList.remove("page-enter");
void app.offsetWidth;
app.classList.add("page-enter");
app.setAttribute("aria-busy","false");
try{app.focus({preventScroll:true})}catch(_){}
requestAnimationFrame(()=>window.scrollTo(0,restoreScroll));
}
}
}
function routeTo(url){
const next=url.pathname+url.search+url.hash;
if(next!==location.pathname+location.search+location.hash){
history.replaceState(Object.assign({},history.state||{},{scrollY:window.scrollY}),"",location.href);
history.pushState({scrollY:0},"",next);
}
navigate(url.href,0);
}
const activeUploads=new Map();
function uploadPanel(){return document.querySelector(".upload-panel")}
function uploadRow(file){
const row=document.createElement("div");
row.className="upload-row";
const name=document.createElement("span");name.className="upload-row-name";name.textContent=file.name;
const bar=document.createElement("div");bar.className="upload-progress";
const fill=document.createElement("div");fill.className="upload-progress-bar";bar.append(fill);
const label=document.createElement("span");label.className="upload-row-state";
row.append(name,bar,label);
return {file,row,name,fill,label};
}
function uploadStatus(item,state,progress){
item.fill.style.width=Math.max(0,Math.min(100,progress||0))+"%";
item.label.textContent=state;
}
function uploadError(panel,status){
if(status===403)return panel.dataset.forbidden;
if(status===413)return panel.dataset.tooLarge;
if(status===503)return panel.dataset.busy;
if(status===507)return panel.dataset.noSpace;
if(status===400)return panel.dataset.badName;
return panel.dataset.failed;
}
function runUploads(batch){
const {panel,queue}=batch;
const cancel=panel.querySelector("#upload-cancel");
cancel.hidden=false;
const next=()=>{
if(queue.length===0){
activeUploads.delete(panel.dataset.uploadUrl);
cancel.hidden=true;
if(batch.changed&&panel.isConnected&&!activeRequest)navigate(location.pathname+location.search,window.scrollY);
return;
}
const item=queue.shift();
const file=item.file;
uploadStatus(item,panel.dataset.uploading,0);
const xhr=new XMLHttpRequest();
batch.request=xhr;
const url=panel.dataset.uploadUrl+"?name="+encodeURIComponent(file.name);
xhr.open("POST",url,true);
xhr.setRequestHeader("X-Casurea-Upload","1");
xhr.setRequestHeader("Content-Type","application/octet-stream");
xhr.upload.onprogress=event=>{if(event.lengthComputable)uploadStatus(item,panel.dataset.uploading,event.loaded/event.total*100)};
xhr.onload=()=>{
if(xhr.status===201){
let name=file.name;
try{name=JSON.parse(xhr.responseText).name||name}catch(_){}
item.name.textContent=name;
batch.changed=true;
uploadStatus(item,panel.dataset.completed,100);
}else uploadStatus(item,uploadError(panel,xhr.status),0);
next();
};
xhr.onerror=()=>{uploadStatus(item,panel.dataset.failed,0);next()};
xhr.onabort=()=>{uploadStatus(item,panel.dataset.cancelled,0);next()};
xhr.send(file);
};
next();
}
function startUploads(files){
const panel=uploadPanel();
if(!panel||!files.length)return;
const destination=panel.dataset.uploadUrl;
const batch=activeUploads.get(destination)||{panel,queue:[],request:null,changed:false};
const status=panel.querySelector("#upload-status");
if(!batch.request)status.replaceChildren();
for(const file of files){const item=uploadRow(file);batch.queue.push(item);status.append(item.row)}
if(batch.request)return;
activeUploads.set(destination,batch);
runUploads(batch);
}
function cancelUploads(){
const panel=uploadPanel();
const batch=panel&&activeUploads.get(panel.dataset.uploadUrl);
if(!batch)return;
for(const item of batch.queue.splice(0))uploadStatus(item,panel.dataset.cancelled,0);
batch.request.abort();
}
function submitForm(form){
const params=new URLSearchParams();
for(const entry of new FormData(form).entries())if(typeof entry[1]==="string")params.set(entry[0],entry[1]);
const url=new URL(form.getAttribute("action")||location.href,location.href);
url.search=params.toString();
const target=targetUrl(url.href);
if(target)routeTo(target);
else form.submit();
}
function start(){
bindTheme();
if("scrollRestoration" in history)history.scrollRestoration="manual";
history.replaceState(Object.assign({},history.state||{},{scrollY:0}),"",location.href);
document.addEventListener("click",event=>{
if(event.defaultPrevented||event.button!==0||event.metaKey||event.ctrlKey||event.shiftKey||event.altKey)return;
const uploadButton=event.target instanceof Element?event.target.closest('#upload-select'):null;
if(uploadButton){const input=document.getElementById("upload-input");if(input)input.click();return}
const uploadCancel=event.target instanceof Element?event.target.closest('#upload-cancel'):null;
if(uploadCancel){cancelUploads();return}
const link=event.target instanceof Element?event.target.closest("a[href]"):null;
if(!link||link.target&&link.target!=="_self")return;
const url=targetUrl(link.href);
if(!url)return;
event.preventDefault();
routeTo(url);
});
document.addEventListener("change",event=>{
const uploadInput=event.target instanceof Element?event.target.closest('#upload-input'):null;
if(uploadInput){const files=Array.from(uploadInput.files||[]);uploadInput.value="";startUploads(files);return}
const select=event.target instanceof Element?event.target.closest("select[data-page-size]"):null;
if(select&&select.form)submitForm(select.form);
});
document.addEventListener("submit",event=>{
const form=event.target instanceof Element?event.target.closest("form.page-jump,form.page-size,form.search-form"):null;
if(!form)return;
event.preventDefault();
submitForm(form);
});
window.addEventListener("popstate",event=>{
const saved=event.state&&Number.isFinite(event.state.scrollY)?event.state.scrollY:0;
navigate(location.href,saved);
});
heartbeat();
setInterval(heartbeat,15000);
document.addEventListener("visibilitychange",()=>{if(!document.hidden)heartbeat()});
navigate(location.pathname+location.search,0);
}
if(document.readyState==="loading")document.addEventListener("DOMContentLoaded",start,{once:true});
else start();
})();
