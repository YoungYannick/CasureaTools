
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
app.innerHTML=page.content;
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
let uploadQueue=[];
let uploadRequest=null;
let uploadRunning=false;
function uploadPanel(){return document.querySelector(".upload-panel")}
function uploadStatus(file,state,progress){
const status=document.getElementById("upload-status");
const panel=uploadPanel();
if(!status||!panel)return null;
let row=Array.from(status.children).find(item=>item.dataset.file===file.name);
if(!row){
row=document.createElement("div");
row.className="upload-row";
row.dataset.file=file.name;
const name=document.createElement("span");name.className="upload-row-name";name.textContent=file.name;
const bar=document.createElement("div");bar.className="upload-progress";
const fill=document.createElement("div");fill.className="upload-progress-bar";bar.append(fill);
const label=document.createElement("span");label.className="upload-row-state";
row.append(name,bar,label);
status.append(row);
}
const fill=row.querySelector(".upload-progress-bar");
const label=row.querySelector(".upload-row-state");
if(fill)fill.style.width=Math.max(0,Math.min(100,progress||0))+"%";
if(label&&state)label.textContent=state;
return row;
}
function uploadError(panel,status){
if(status===403)return panel.dataset.forbidden;
if(status===413)return panel.dataset.tooLarge;
if(status===503)return panel.dataset.busy;
if(status===507)return panel.dataset.noSpace;
if(status===400)return panel.dataset.badName;
return panel.dataset.failed;
}
function runUploads(){
if(uploadRunning||uploadQueue.length===0)return;
const panel=uploadPanel();
if(!panel)return;
uploadRunning=true;
const cancel=document.getElementById("upload-cancel");
if(cancel)cancel.hidden=false;
const next=()=>{
if(uploadQueue.length===0){
uploadRunning=false;uploadRequest=null;
if(cancel)cancel.hidden=true;
setTimeout(()=>navigate(location.pathname+location.search,window.scrollY),350);
return;
}
const file=uploadQueue.shift();
uploadStatus(file,panel.dataset.uploading,0);
const xhr=new XMLHttpRequest();
uploadRequest=xhr;
const url=panel.dataset.uploadUrl+"?name="+encodeURIComponent(file.name);
xhr.open("POST",url,true);
xhr.setRequestHeader("X-Casurea-Upload","1");
xhr.setRequestHeader("Content-Type","application/octet-stream");
xhr.upload.onprogress=event=>{if(event.lengthComputable)uploadStatus(file,panel.dataset.uploading,event.loaded/event.total*100)};
xhr.onload=()=>{
if(xhr.status===201){
let name=file.name;
try{name=JSON.parse(xhr.responseText).name||name}catch(_){}
uploadStatus(file,panel.dataset.completed+" · "+name,100);
}else uploadStatus(file,uploadError(panel,xhr.status),0);
next();
};
xhr.onerror=()=>{uploadStatus(file,panel.dataset.failed,0);next()};
xhr.onabort=()=>{uploadStatus(file,panel.dataset.cancelled,0);next()};
xhr.send(file);
};
next();
}
function startUploads(files){
const panel=uploadPanel();
if(!panel)return;
for(const file of files){uploadQueue.push(file);uploadStatus(file,"",0)}
runUploads();
}
function cancelUploads(){
if(uploadRequest)uploadRequest.abort();
if(uploadQueue.length){
const panel=uploadPanel();
const files=uploadQueue.splice(0);
for(const file of files)uploadStatus(file,panel?panel.dataset.cancelled:"",0);
}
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
if(uploadInput){startUploads(Array.from(uploadInput.files||[]));return}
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
