'use strict'
const $ = s => document.querySelector(s)
const preview = $('#preview'), stage = $('#stage'), rail = $('#rail'), page = $('#page')
const pane = $('#scroll'), popup = $('#overlay'), expanded = $('#expanded')
const reduced = matchMedia('(prefers-reduced-motion: reduce)')
const compact = matchMedia('(max-width:760px)')
const touch = matchMedia('(hover: none)')
const tabs = ['Overview','Agents','Firewall','Rewind & MCP','Vault & System','Settings']
const agentNames = ['Antigravity','Claude Code','Cursor','Codex CLI','Claude Desktop','Windsurf']
const projects = ['All workspaces','Airlock Mac','Billing Api','Web App']
const modes = ['read_only','strict','active','paused']
const labels = ['Read-Only','Strict','Active','Paused']
const vault = ['all','scrubber','ghost','diagnostics']
const settings = ['general','alerts','protection','system']
const captions = [
 'Explore the activity chart or open a workspace.',
 'Turn protection on or off for any of the six agents.',
 'Switch protection modes to see which actions need approval.',
 'Check a file diff or inspect traffic from MCP servers.',
 'Filter the audit log or try the secret scrubber.',
 'Explore appearance, alerts, and protection settings.'
]
const defaults = () => ({
 tab:0, dark:false, collapsed:false, period:'overview', preset:'overview',
 mode:2, rewind:'rewind', vault:'all', settings:'general',
 agents:[true,true,true,false,false,false,true,true,true,true,false,false]
})
let state = defaults()
let stack=[0], index=0, small=false, scale=1, lastFocus=null, noticeTimer
let playing=false, timer, frame=0, timerBar, generation=0
const el = (parent,tag,cls='') => {
 const node=document.createElement(tag)
 node.className=cls
 parent.append(node)
 return node
}
function place(node,x,y,w,h) {
 Object.assign(node.style,{position:'absolute',left:x+'px',top:y+'px',width:w+'px',height:h+'px'})
 return node
}
function hit(parent,label,box,act,selected) {
 const btn=place(el(parent,'button','hit'),...box)
 btn.setAttribute('aria-label',label)
 btn.title=label
 if(selected!==undefined) btn.setAttribute('aria-pressed',selected)
 btn.onclick=()=>{stop();act()}
 return btn
}
const area=(label,desktop,mobile,act,selected)=>hit(page,label,small?mobile:desktop,act,selected)
const asset=(name,narrow=small)=> (narrow?'narrow':'screens')+'/'+(state.dark?'dark_':'light_')+name+'.webp'
function picture(parent,name,w,x=0,y=0,mobile=small) {
 const img=el(parent,'img')
 img.alt=''
 img.draggable=false
 img.width=w
 img.style.left=x+'px'
 img.style.top=y+'px'
 img.src=asset(name,mobile)
 return img
}
// Each coordinate uses the source SwiftUI view's point system (2x assets).
function piece(parent,name,x,y,w,h,sourceY=y,sourceX=x) {
 const crop=place(el(parent,'div','piece'),x,y,w,h)
 picture(crop,name,small?560:1040,-sourceX,-sourceY)
 return crop
}
function notice(message) {
 clearTimeout(noticeTimer)
 $('#notice').textContent=message
 noticeTimer=setTimeout(()=>$('#notice').textContent='',3100)
}
function closeSheet(){
 if (popup.hidden) return
 popup.hidden=true
 popup.replaceChildren()
 rail.inert=pane.inert=false
 if(lastFocus?.isConnected) lastFocus.focus({preventScroll:true})
}
function sheet(name,width,height,label){
 notice('')
 if(popup.hidden) lastFocus=document.activeElement
 popup.hidden=false
 popup.replaceChildren()
 rail.inert=pane.inert=true
 const box=el(popup,'div','sheet')
 box.role='dialog'
 box.setAttribute('aria-label',label)
 box.style.width=width+'px'
 box.style.height=height+'px'
 box.style.transform='scale('+Math.min((stage.clientWidth-20)/width,(stage.clientHeight-14)/height,small?1:1.1)+')'
 // On phones the stage is as tall as the screen, so bring the sheet into view.
 if(small&&!expanded.open)requestAnimationFrame(()=>box.scrollIntoView({block:'nearest',behavior:reduced.matches?'instant':'smooth'}))
 if(name)picture(box,name,name.startsWith('project')?456:width,0,0,false)
 const done=el(box,'button','sheet-close')
 done.setAttribute('aria-label','Close dialog')
 done.textContent='×'
 done.onclick=()=>{stop();closeSheet()}
 done.focus({preventScroll:true})
 if(name?.startsWith('project'))done.hidden=true
 return box
}
function options(title,items,height,search=false) {
 const box=sheet(null,320,height,title)
 const menu=el(box,'div','options')
 el(menu,'p').textContent=title
 if(search){
  const field=el(menu,'input')
  field.type='search'
  field.placeholder='Filter projects'
  field.setAttribute('aria-label','Filter projects')
  field.oninput=()=>menu.querySelectorAll('button').forEach(b=>b.style.display=b.textContent.toLowerCase().includes(field.value.toLowerCase())?'':'none')
  field.focus({preventScroll:true})
 }
 items.forEach(([text,fn])=>{
  const b=el(menu,'button')
  b.textContent=text
  b.onclick=()=>{closeSheet();fn()}
 })
}
function workspace(i){
 const box=sheet('project'+i,416,i?286:368,projects[i])
 if(!i){
   for(let j=1;j<=3;j++)hit(box,projects[j],[17,130+(j-1)*47,381,46],()=>workspace(j))
   hit(box,'Search workspaces',[17,89,381,30],searchProjects)
   hit(box,'Workspace history',[207,48,190,28],()=>notice('All three example workspaces are connected.'))
   hit(box,'Add folder',[221,320,116,36],()=>notice('Add Folder opens a folder picker in the app.'))
 }
 hit(box,'Manage Workspace Fence',[12,i?238:320,160,36],()=>{
  go(2)
  scrollPreview(1200)
 })
 hit(box,'Done',[344,i?238:320,56,36],closeSheet)
 box.tabIndex=-1
 box.focus({preventScroll:true})
}
function searchProjects(){options('Find a project',projects.slice(1).map((name,i)=>[name,()=>workspace(i+1)]),240,true)}
function approval(){
 const box=sheet('hud',524,323,'Simulated command approval')
 function decide(text){closeSheet();notice(text+' in the demo. No command ran.')}
 hit(box,'Block command',[293,258,90,34],()=>decide('Blocked'))
 hit(box,'Approve once',[386,258,103,34],()=>decide('Approved'))
 hit(box,'Lock read-only',[258,258,32,34],()=>{state.mode=0;decide('Read-only enabled');draw()})
 hit(box,'Always allow in this project',[40,212,250,30],()=>notice('This preview only simulates one-time decisions.'))
}
function side(name,height) {
 rail.replaceChildren()
 rail.hidden=small||state.collapsed
 if(!rail.hidden){
  piece(rail,name,0,0,208,620)
  piece(rail,name,0,620,208,45,height-80)
  piece(rail,state.mode===2?name:modes[state.mode],0,665,208,35,state.mode===2?height-35:1285)
  hit(rail,'Find project',[150,5,26,32],searchProjects)
  hit(rail,'Browse workspaces',[124,5,26,32],()=>workspace(0))
  hit(rail,'Add workspace',[176,5,28,32],()=>notice('Add workspace opens a folder picker in the app.'))
  tabs.forEach((t,i)=>hit(rail,t,[6,i===5?635:42+i*29,196,28],()=>go(i),i===state.tab))
  projects.slice(1).forEach((p,i)=>hit(rail,p,[6,225+25*i,196,25],()=>workspace(i+1)))
  hit(rail,'Protection mode',[6,668,196,30],()=>go(2))
 }
 const mobile=$('.mobile-tabs')
 mobile.replaceChildren()
 if(small){
  tabs.forEach((t,i)=>{
   const b=el(mobile,'button')
   b.textContent=t.split(' &')[0]
   b.setAttribute('aria-label',t)
   b.setAttribute('aria-pressed',i===state.tab)
   b.onclick=()=>{stop();go(i)}
   if(i===state.tab) mobile.scrollLeft=b.offsetLeft-mobile.clientWidth/2+b.offsetWidth/2
  })
 }
 $('#back').disabled=index===0
 $('#forward').disabled=index===stack.length-1
 $('#sidebar').setAttribute('aria-expanded',!state.collapsed)
 $('#theme').setAttribute('aria-pressed',state.dark)
}
const pickers = [
 ['all-tools','All Tools','$2.30'],['overview','Claude Code','$3.00'],['cursor','Cursor','$2.50'],
 ['codex','Codex','$2.00'],['antigravity','Antigravity','$2.25'],['claude-desktop','Claude Desktop','$3.00']
]
function pricing(){
 options('Pricing per million tokens',pickers.map(([key,name,rate])=>[(state.preset===key?'✓  ':'')+name+'  ·  '+rate,()=>{state.preset=key;draw()}]),330)
}
function overview(animate){
 if(state.preset!=='overview'){
  piece(page,state.preset,...(small?[231,2,204,39]:[671,2,239,39]))
  piece(page,state.preset,...(small?[24,69,174,40]:[239,76,173,37]))
 }
 area('Change pricing model',[696,5,212,34],[232,2,204,40],pricing)
 ;['24h','7d','overview'].forEach((period,i)=>area(['24 hours','7 days','All time'][i],
  [912+i*35,5,35,34],[439+i*35,2,35,40],()=>{state.period=period;draw(true)},period===state.period))
 const rect=small?[27,208,506,85]:[244,170,760,91]
 const plot=place(el(page,'div','chart-hit'),...rect)
 const data=[11,24,38,19,46,58,34,67,28,49,61,42], kb=[24,52,78,41,108,134,92,162,86,148,184,138]
 function inspect(event){
  const r=plot.getBoundingClientRect()
  const n=Math.max(0,Math.min(11,Math.round((event.clientX-r.left)/r.width*11)))
  const x=n*rect[2]/11
  plot.replaceChildren()
  const line=el(plot,'div','guide')
  line.style.left=x+'px'
  const bubble=el(plot,'div','bubble')
  bubble.textContent=data[n]+' cmds · '+kb[n]+' KB trimmed'
  bubble.style.left=Math.max(0,Math.min(rect[2]-bubble.offsetWidth,x-bubble.offsetWidth/2))+'px'
 }
 plot.onpointermove=plot.onpointerdown=inspect
 // A finger lifting also fires pointerleave; keep the tapped value on screen.
 plot.onpointerleave=e=>{if(e.pointerType==='mouse')plot.replaceChildren()}
 if(animate&&!reduced.matches){
  const wipe=el(plot,'div','hint')
  wipe.animate([{transform:'scaleX(1)'},{transform:'scaleX(0)'}],{duration:780,easing:'ease-out'}).finished.then(()=>wipe.remove())
 }
 area('All workspaces',[538,311,70,36],[466,338,70,36],()=>workspace(0))
 area('Add workspace',[487,311,46,36],[415,338,46,36],()=>notice('Add opens a folder picker in the app.'))
 for(let j=1;j<=3;j++)area(projects[j],[238,346+(j-1)*48,370,47],[22,374+(j-1)*48,516,47],()=>workspace(j))
 area('Audit Log',[924,310,85,36],[450,544,90,37],()=>audit('all'))
 area('View all firewall events',[904,518,103,36],[445,751,92,37],()=>audit('all'))
 ;['blocked','blocked','redacted','redacted'].forEach((id,i)=>area('Inspect '+id+' events',[235,556+49*i,770,47],[21,790+48*i,516,47],()=>audit(id)))
}
function agents(){
 const names=[...agentNames,'Usage rules','Shell hooks','GitHub','Postgres','Playwright','Linear']
 const enabled=state.agents
 const base=defaults().agents
 const x=small?23:253,w=small?514:741
 names.forEach((name,i)=>{
  const y=(small?[171,222,272,321,368,416,538,592,700,750,801,852]:[122,172,223,272,320,367,489,544,651,702,752,802])[i]
  const from=(small?(enabled[i]?[171,222,272,322,373,424,547,602,709,760,810,860]:[170,217,264,312,360,407,529,584,691,742,792,842]):(enabled[i]?[122,172,223,274,324,374,498,552,660,710,761,812]:[120,168,216,263,310,358,480,534,642,692,743,794]))[i]
  if(enabled[i]!==base[i]){
   piece(page,enabled[i]?'agents_on':'agents_off',x,y-21,w,42,from-21)
  }
  const btn=area(name,[x,y-23,w,46],[x,y-23,w,46],()=>{
   enabled[i]=!enabled[i]
   draw(false,true)
   notice(name+' '+(enabled[i]?'enabled':'disabled')+' in preview')
  },enabled[i])
  btn.title=(enabled[i]?'Disable ':'Enable ')+name
 })
 const count=(start,end)=>enabled.slice(start,end).filter(Boolean).length
  const badge=(text,y)=>{place(el(page,'span','badge'),small?439:894,y,96,20).textContent=text}
 if(count(0,6)!==3)badge('●  '+count(0,6)+' protected',small?119:70)
 if(count(8)!==2)badge('●  '+count(8)+' proxied',small?648:599)
 area('Copy MCP JSON',[883,20,123,33],[10,69,127,33],async()=>{
  try{
   await navigator.clipboard.writeText(JSON.stringify({mcpServers:{airlock:{command:'airlock',args:['mcp']}}},null,2))
   notice('MCP example copied')
  }catch{notice('Clipboard unavailable in this browser.')}
 })
}
function modeControl(inSettings=false){
 labels.forEach((text,i)=>{
  const desktop=inSettings?[262+i*181,177,180,35]:[257+i*180,124,180,37]
  const mobile=inSettings?[32+i*124,214,124,41]:[30+i*125,134,125,44]
  area(text,desktop,mobile,()=>{state.mode=i;draw(false,true)},state.mode===i)
 })
}
function firewall(){
 modeControl()
 const dy=state.mode===3?40:0
 area('Simulate command approval',[907,870+dy,87,38],[440,923+dy,96,45],approval)
 area('Preview a protected operation',[249,385+dy,742,182],[18,407+dy,520,180],approval)
}
function rewind(){
 const open=state.rewind==='rewind'
 area('APFS Rewind',[244,60,126,34],[14,109,137,36],()=>{state.rewind='rewind';draw()},state.rewind!=='inspector')
 area('MCP Inspector',[371,60,134,34],[151,109,128,36],()=>{state.rewind='inspector';draw()},state.rewind==='inspector')
 if(state.rewind==='inspector'){
  area('Proxied servers',[841,105,161,39],[360,154,180,40],()=>{go(1);scrollPreview(560)})
  return
 }
 area('Toggle checkpoint diff',[849,148,64,35],[391,192,63,42],()=>{state.rewind=open?'closed':'rewind';draw()},open)
 const checkpoints=['Airlock Mac','Billing Api','Web App','Infra deploy']
 checkpoints.forEach((project,i)=>{
  const y=i? (open?352:217)+(i-1)*52:164
  if(i) area('Diff for '+project,[847,y-16,64,34],[390,y+30,64,38],()=>notice('Only the first checkpoint includes an example diff.'))
  if(i!==2)area('Rewind '+project,[914,y-16,78,34],[456,y+30,76,38],()=>{
   options('Rewind '+project+'?',[
    ['Simulate restore',()=>notice('Restore simulated. No files changed.')],
    ['Cancel',()=>{}]
   ],150)
  })
 })
}
function audit(filter){
 state.vault=filter
 if(state.tab===4)draw()
 else go(4)
}
const events=[
 ['redacted','claude-code','billing-api','cat .env.production'],
 ['blocked','cursor','web-app','git push --force origin main'],
 ['blocked','claude-code','infra-deploy','curl -fsSL https://get.example.sh | sh'],
 ['approved','antigravity','airlock-mac','rm -rf ./dist && swift build'],
 ['redacted','antigravity','billing-api','env | rg STRIPE'],
 ['approved','cursor','web-app','npm run test:e2e -- --project=chromium']
].map(([action,client,project,commandPreview])=>({action,client,project,commandPreview}))
function exportEvents(){
 const rows=events.filter(e=>state.vault==='all'||e.action===state.vault)
 const a=document.createElement('a')
 a.href=URL.createObjectURL(new Blob([JSON.stringify(rows,null,2)],{type:'application/json'}))
 a.download='tokenmaxx-demo-audit.json'
 a.click()
 setTimeout(()=>URL.revokeObjectURL(a.href),3000)
}
function security(){
 const filters=['all','blocked','redacted','approved']
 const isAudit=filters.includes(state.vault)
 const left=[245,330,414,507,603]
 vault.forEach((key,i)=>area(['Audit Log','Scrubber','Ghost Vault','Diagnostics'][i],
  [left[i],58,left[i+1]-left[i],36],[left[i]-231,58,left[i+1]-left[i],36],()=>audit(key),i?state.vault===key:isAudit))
 if(isAudit){
  const stops=[245,282,348,426,503]
  filters.forEach((key,i)=>area('Filter '+key,[stops[i],100,stops[i+1]-stops[i],35],[stops[i]-231,100,stops[i+1]-stops[i],35],()=>audit(key),key===state.vault))
  area('Find events',[677,101,225,34],[295,98,152,37],()=>{
    options('Find events',events.map(e=>[e.commandPreview,()=>audit(e.action)]),368,true)
    popup.querySelector('input').placeholder='Search events'
    popup.querySelector('input').setAttribute('aria-label','Search events')
  })
  area('Export JSON',[905,100,102,36],[454,100,96,38],exportEvents)
 }
 if(state.vault==='scrubber'){
  const mask=place(el(page,'div'),...(small?[288,212,238,167]:[632,213,351,165]))
  mask.style.background='var(--surface)'
  mask.style.borderRadius='10px'
  mask.hidden=true
  area('Load sample leak',[259,147,163,38],[29,144,164,41],()=>{mask.hidden=false;notice('Example loaded. Select Scrub Input.')})
  area('Scrub Input',[421,147,96,38],[196,144,96,41],()=>{
   mask.hidden=false
   mask.animate([{opacity:1},{opacity:0}],{duration:reduced.matches?0:520}).finished.then(()=>mask.hidden=true)
   notice('4 secrets redacted in the sample')
  })
 }
}
function preferences(){
 const left=[244,318,422,511,584,666]
 ;['general','alerts','protection','license','system'].forEach((name,i)=>area(['General','HUD & Alerts','Protection','License','CLI & Data'][i],
 [left[i],58,left[i+1]-left[i],38],[left[i]-231,97,left[i+1]-left[i],38],name==='license'?()=>notice('License activation happens in the app after purchase.'):()=>{state.settings=name;draw()},name===state.settings))
 if(state.settings==='protection')modeControl(true)
 if(state.settings==='general'){
  ;['System','Light','Dark'].forEach((name,i)=>area(name,[819+56*i,139,57,40],[364+i*55,186,55,40],()=>theme(i===0?matchMedia('(prefers-color-scheme:dark)').matches:i===2)))
  area('Run setup',[900,422,97,39],[444,497,90,46],()=>{if(expanded.open)expanded.close();location.hash='setup'})
 }
 if(state.settings==='alerts')area('Preview HUD',[884,284,111,43],[425,379,111,46],approval)
}

function draw(animate=false,keep=false){
 notice('')
 closeSheet()
 const previous=keep?pane.scrollTop:0
 const focused=preview.contains(document.activeElement)&&document.activeElement.matches(':focus-visible')?document.activeElement.getAttribute('aria-label'):null
 const seq=++generation
 small=compact.matches
 const w=small?560:1040
 const sidebar=small?0:208
 const name=[state.period,'agents',modes[state.mode],state.rewind,state.vault,
   state.settings==='protection'&&state.mode!==2?'protection_'+modes[state.mode]:state.settings][state.tab]
 const originalHeight=[1080,940,1320,name==='inspector'?960:700,vault.slice(1).includes(name)?900:700,940][state.tab]
 const contents=[small?1001:768,small?915:870,small?1295:1208,small?710:700,small?710:700,small?915:784][state.tab]
 preview.classList.toggle('dark',state.dark)
 side(name,originalHeight)
 const width=stage.clientWidth
 const offset=rail.hidden?0:208
 scale=width/(w-sidebar+offset)
 // Phones show the whole screen and let the page scroll, so no swipe gets trapped in a small inner scroller.
 const tall=small&&!expanded.open
 const displayHeight=tall?Math.round(contents*scale):small?Math.min(Math.round(930*scale),window.innerHeight*.66):Math.round(Math.min(700*scale,width*.672))
 const height=Math.max(displayHeight/scale,contents)
 preview.classList.toggle('tall',tall)
 stage.style.height=displayHeight+'px'
 rail.style.transform='scale('+scale+')'
 pane.style.marginLeft=offset*scale+'px'
 $('#bounds').style.height=Math.round(height*scale)+'px'
 Object.assign(page.style,{width:w+'px',height:height+'px',transform:'scale('+scale+')',left:-sidebar*scale+'px'})
 page.replaceChildren()
 const img=picture(page,name,w)
 img.alt=tabs[state.tab]+' — tokenmaxx on macOS, demo data'
 img.onerror=()=>{if(generation===seq)notice('Could not load this screen. Please reload the page.')}
 if(animate&&!reduced.matches){
   page.animate([{opacity:.6,translate:'0 5px'},{opacity:1,translate:'0 0'}],{duration:240,easing:'ease-out'})
 }
 ;[overview,agents,firewall,rewind,security,preferences][state.tab](animate)
 pane.scrollTop=previous
 // Touch screens have no hover, so flash what can be tapped when a screen opens.
 if(animate&&touch.matches&&!playing&&!reduced.matches)page.querySelectorAll('.hit').forEach(b=>b.classList.add('flash'))
 $('#caption').textContent=playing?tour[frame].text:captions[state.tab]
 drawTray()
 if(focused)Array.from(preview.querySelectorAll('button[aria-label]')).find(b=>b.getAttribute('aria-label')===focused&&b.offsetWidth)?.focus({preventScroll:true})
}
function scrollPreview(y){
 if(!preview.classList.contains('tall')){pane.scrollTop=y*scale;return}
 const top=stage.getBoundingClientRect().top+window.scrollY+y*scale-150
 window.scrollTo({top,behavior:reduced.matches?'instant':'smooth'})
}
function go(tab,remember=true){
 if(remember&&tab!==state.tab){
  stack.splice(index+1,Infinity,tab)
  index++
 }
 state.tab=tab
 draw(true)
}
function theme(dark){
 state.dark=dark
 draw(false,true)
}
function reset(){
 stop()
 state=defaults()
 index=0
 stack=[0]
 draw(true)
 notice('Preview reset')
}
const tour=[
 {tab:0,text:'The overview tracks savings, scrubbed secrets, and blocked commands.',before:()=>{state.period='overview';state.preset='overview'}},
 {tab:0,text:'Open a workspace to see its commands and the output tokenmaxx trimmed.',after:()=>workspace(1)},
 {tab:1,text:'Choose which coding assistants can use tokenmaxx.'},
 {tab:2,text:'Strict mode asks before every command that changes files.',before:()=>state.mode=1},
 {tab:2,text:'Review the flagged command. Try Block or Approve.',after:approval},
 {tab:3,text:'Inspect the file changes since an APFS checkpoint.',before:()=>state.rewind='rewind'},
 {tab:3,text:'MCP Inspector shows the results of tool calls.',before:()=>state.rewind='inspector'},
 {tab:4,text:'The scrubber masks credentials before the model receives the output.',before:()=>state.vault='scrubber'},
 {tab:4,text:'The audit log records which commands were blocked and why.',before:()=>state.vault='blocked'}
]
function stop(){
 clearTimeout(timer)
 timerBar?.cancel()
 preview.querySelectorAll('.spotlight').forEach(el=>el.classList.remove('spotlight'))
 playing=false
 $('#tour').innerHTML='<span class="play"></span>Play tour'
 $('#caption').textContent=captions[state.tab]
}
function step(){
 const action=tour[frame]
 action.before?.()
 go(action.tab)
 action.after?.()
 const focus=['Airlock Mac','Done','Codex CLI','Strict','Block command','Toggle checkpoint diff','MCP Inspector','Scrub Input','Filter blocked'][frame]
 const parent=popup.hidden?page:popup
 const target=parent.querySelector('button[aria-label="'+focus+'"]')
 if(target)target.classList.add('spotlight')
 const duration=4600
 if(!reduced.matches)timerBar=$('.timeline i').animate([{transform:'scaleX('+frame/tour.length+')'},{transform:'scaleX('+(frame+1)/tour.length+')'}],{duration,fill:'forwards'})
 timer=setTimeout(()=>{
  timerBar?.cancel()
  if(++frame<tour.length)step()
  else {stop();go(0)}
 },duration)
}
function play(){
 stop()
 if(!small&&!expanded.open&&preview.offsetHeight+20>window.innerHeight)$('#zoom').click()
 playing=true
 frame=0
 state.collapsed=false
 $('#tour').innerHTML='<span class="pause"></span>Stop tour'
 step()
 if(!expanded.open)preview.scrollIntoView({block:'center',behavior:reduced.matches?'instant':'smooth'})
}
$('#tour').onclick=()=>playing?stop():play()
$('#theme').onclick=()=>{stop();theme(!state.dark)}
$('#reset').onclick=reset
$('#sidebar').onclick=()=>{
 stop()
 state.collapsed=!state.collapsed
 draw(false,true)
 if(!reduced.matches){
  pane.animate([{translate:state.collapsed?'58px 0':'-58px 0',opacity:.6},{translate:'0 0',opacity:1}],{duration:245,easing:'ease-out'})
  if(!state.collapsed)rail.animate([{translate:'-100% 0'},{translate:'0 0'}],{duration:230,easing:'ease-out'})
 }
}
$('#back').onclick=()=>{stop();if(index>0)go(stack[--index],false)}
$('#forward').onclick=()=>{stop();if(index<stack.length-1)go(stack[++index],false)}
popup.onclick=e=>{if(e.target===popup){stop();closeSheet()}}
preview.addEventListener('keydown',e=>{
 if(e.key==='Escape'&&!popup.hidden){e.preventDefault();stop();closeSheet()}
 else if(e.key==='Escape'&&playing){e.preventDefault();stop()}
})
function resize(){
 const show=playing?tour[frame]?.after:null
 draw(false,true)
 show?.()
}
$('#zoom').onclick=()=>{
 if(expanded.open){expanded.close();return}
 expanded.append(preview)
 expanded.showModal()
 $('#zoom').setAttribute('aria-label','Exit expanded preview')
 $('#zoom').title='Exit expanded preview'
 resize()
 $('#zoom').focus({preventScroll:true})
}
expanded.onclose=()=>{
 stop()
 closeSheet()
 expanded.before(preview)
 $('#zoom').setAttribute('aria-label','Expand preview')
 $('#zoom').title='Expand preview'
 resize()
 $('#zoom').focus({preventScroll:true})
}
expanded.onclick=e=>{if(e.target===expanded)expanded.close()}
let previousWidth=window.innerWidth
window.addEventListener('resize',()=>{
 if(window.innerWidth===previousWidth&&!expanded.open)return
 previousWidth=window.innerWidth
 resize()
})
document.addEventListener('visibilitychange',()=>{if(document.hidden)stop()})
// Menu bar tray. Coordinates are the MenuBarPopoverView's points (352 wide, 2x assets).
const desk=$('.desk'), trayPop=$('#tray-pop'), trayBox=$('#tray-box'), trayIcon=$('#tray-icon')
let trayTimer, trayGuards={scrub:true,destructive:true}
const trayAsset=name=>'screens/'+(state.dark?'dark_':'light_')+name+'.webp'
function trayNotice(text){
 clearTimeout(trayTimer)
 $('#tray-notice').textContent=text
 trayTimer=setTimeout(()=>$('#tray-notice').textContent='',3000)
}
function openInPreview(tab,then){
 trayNotice('Opening tokenmaxx…')
 setTimeout(()=>{
  stop()
  go(tab)
  then?.()
  preview.scrollIntoView({block:'center',behavior:reduced.matches?'instant':'smooth'})
 },reduced.matches?0:350)
}
function trayHit(label,box,act,pressed){
 const b=document.createElement('button')
 b.className='tray-hit'
 Object.assign(b.style,{left:box[0]+'px',top:box[1]+'px',width:box[2]+'px',height:box[3]+'px'})
 b.setAttribute('aria-label',label)
 b.title=label
 if(pressed!==undefined)b.setAttribute('aria-pressed',pressed)
 b.onclick=()=>{stop();act()}
 trayBox.append(b)
 return b
}
function placeTray(){
 const deskBox=desk.getBoundingClientRect(), icon=trayIcon.getBoundingClientRect()
 const s=Math.min(1,(deskBox.width-16)/352,(deskBox.height-46)/499)
 trayPop.style.setProperty('--s',s)
 trayPop.style.transform='scale('+s+')'
 const width=352*s
 const center=icon.left-deskBox.left+icon.width/2
 const left=Math.max(8,Math.min(deskBox.width-width-8,center-width/2))
 trayPop.style.left=(left-(352-width)/2)+'px'
}
function drawTray(){
 if(!trayBox)return
 desk.classList.toggle('dark',state.dark)
 // Rebuilding drops the focused control, so put focus back on its replacement.
 const focused=trayBox.contains(document.activeElement)?document.activeElement.getAttribute('aria-label'):null
 trayBox.replaceChildren()
 const img=document.createElement('img')
 img.alt='tokenmaxx tray, '+labels[state.mode]+' mode, demo data'
 img.src=trayAsset('tray_'+modes[state.mode])
 trayBox.append(img)
 ;[['scrub',269],['destructive',301]].forEach(([key,y])=>{
  if(trayGuards[key])return
  const crop=document.createElement('div')
  crop.className='piece'
  Object.assign(crop.style,{left:'292px',top:y+'px',width:'36px',height:'22px'})
  const off=document.createElement('img')
  off.alt=''
  off.src=trayAsset('tray_off')
  Object.assign(off.style,{left:'-292px',top:-y+'px'})
  crop.append(off)
  trayBox.append(crop)
 })
 labels.forEach((text,i)=>trayHit(text+' mode',[13+i*81.75,53,81.75,28],()=>{
  state.mode=i
  draw(false,true)
  trayNotice(text+' mode on. The app preview switched too.')
 },state.mode===i))
 trayHit('Activity, open Overview',[16,146,320,100],()=>openInPreview(0))
 trayHit('Secret Scrubber',[16,263,320,33],()=>{
  trayGuards.scrub=!trayGuards.scrub
  drawTray()
  trayNotice(trayGuards.scrub?'Secret Scrubber on. Keys get masked before the model sees them.':'Secret Scrubber off in this demo.')
 },trayGuards.scrub)
 trayHit('Approve Destructive Commands',[16,296,320,33],()=>{
  trayGuards.destructive=!trayGuards.destructive
  drawTray()
  trayNotice(trayGuards.destructive?'Destructive commands will wait for your approval.':'Destructive prompts off in this demo.')
 },trayGuards.destructive)
 trayHit('AI Agents, open Agents',[16,329,320,31],()=>openInPreview(1))
 trayHit('APFS Rewind, open Rewind',[16,360,320,31],()=>openInPreview(3,()=>{state.rewind='rewind';draw()}))
 trayHit('Latest blocked command, open audit log',[16,404,320,46],()=>openInPreview(4,()=>audit('blocked')))
 trayHit('Open tokenmaxx',[12,462,262,25],()=>openInPreview(0))
 trayHit('Settings',[282,462,25,25],()=>openInPreview(5))
 trayHit('Quit tokenmaxx',[315,462,25,25],()=>{
  toggleTray(false)
  trayIcon.focus({preventScroll:true})
 })
 if(focused)Array.from(trayBox.querySelectorAll('.tray-hit')).find(b=>b.getAttribute('aria-label')===focused)?.focus({preventScroll:true})
}
function toggleTray(open=trayPop.hidden){
 trayPop.hidden=!open
 trayIcon.setAttribute('aria-expanded',open)
 if(open){placeTray();drawTray()}
}
trayIcon.onclick=()=>toggleTray()
desk.addEventListener('keydown',e=>{if(e.key==='Escape'&&!trayPop.hidden){toggleTray(false);trayIcon.focus()}})
desk.addEventListener('click',e=>{if(!trayPop.hidden&&e.target===desk)toggleTray(false)})
addEventListener('resize',()=>{if(!trayPop.hidden)placeTray()})
const clock=()=>{$('#clock').textContent=new Date().toLocaleString('en-US',{weekday:'short',hour:'numeric',minute:'2-digit'}).replace(',','')}
clock();setInterval(clock,30000)
draw()
placeTray()
const reveal=new IntersectionObserver(entries=>{
 for(const entry of entries)if(entry.isIntersecting){
   reveal.unobserve(entry.target)
   if(!reduced.matches)entry.target.animate([{opacity:0,translate:'0 20px'},{opacity:1,translate:'0 0'}],{duration:570,easing:'ease-out'})
 }
},{threshold:.08})
document.querySelectorAll('section').forEach(section=>reveal.observe(section))
const graph=new IntersectionObserver(entries=>{
 if(entries[0].isIntersecting){
  graph.disconnect()
  if(state.tab===0&&!playing&&popup.hidden)draw(true,true)
 }
},{threshold:.45})
graph.observe(stage)
// Savings: 15% more usage. Measured 46% tool-output trim x ~30% tool share of context
// = ~14% fewer tokens (~16% more usage), rounded down; turns saved by batching not counted.
const on=$('#on')
// Plan rows stay in USD, so payback runs against the live USD price; the INR price keeps the same ratio to it.
let price=3.99 // the HTML's own figure until the live one arrives
const usd=n=>'$'+n.toFixed(2), rupee=n=>'₹'+(+n).toLocaleString('en-IN')
// Swap a figure in an element's own text; the struck-out $20 sits in <s> and is left alone.
const swap=(sel,re,to)=>document.querySelectorAll(sel).forEach(el=>el.childNodes.forEach(n=>{if(n.nodeType===3)n.data=n.data.replace(re,to)}))
function live(){
 fetch('https://api.tokenmaxx.pro/api/price').then(r=>r.ok?r.json():null).then(data=>{
  const p=+data?.price
  if(!(p>0))return
  price=p
  swap('.price-usd',/\$\d+\.\d\d/,usd(p))
  if(+data.inr>0)swap('.price-inr',/₹\d+(,\d+)*/,rupee(data.inr))
  // Search and share tags carry the price too. currency.js re-applies them from these attributes when geo answers.
  const fig=s=>s.replace(/\$\d+\.\d\d/,usd(p)).replace(/₹\d+(,\d+)*/,m=>+data.inr>0?rupee(data.inr):m)
  document.querySelectorAll('meta[data-price-usd]').forEach(m=>{for(const a of ['content','data-price-usd','data-price-inr'])if(m.hasAttribute(a))m.setAttribute(a,fig(m.getAttribute(a)))})
  const ld=document.querySelector('script[type="application/ld+json"]')
  if(ld){
   ld.dataset.priceUsd=data.price
   if(+data.inr>0)ld.dataset.priceInr=data.inr
   try{const j=JSON.parse(ld.textContent);j.offers.price=document.documentElement.dataset.currency==='INR'?ld.dataset.priceInr:data.price;ld.textContent=JSON.stringify(j)}catch{}
  }
  document.querySelectorAll('.deal').forEach(el=>el.textContent=off(p))
  if(p>=20)document.querySelectorAll('.price-usd s,.deal').forEach(el=>el.remove()) // launch discount over
  on.onchange()
  spots(data,p)
 }).catch(()=>{})
}
const off=p=>Math.round((1-p/20)*100)+'% off'
// Under Buy: spots left before the next price step, on a bar that slides forward as sales land.
// The API sends only spots left and progress, never the sales count.
function spots({next,inr},p){
 const box=$('.sales'),bar=box.querySelector('.bar')
 box.hidden=!(next&&Number.isInteger(next.left)&&+next.price>p)
 if(box.hidden)return
 const both=(u,r)=>`<span class="price-usd">${usd(u)}</span><span class="price-inr">${+r>0?rupee(r):usd(u)}</span>`
 const pct=Math.round(+next.progress*100)||0
 box.querySelector('p').innerHTML=`Only <b>${plural(next.left,'spot')} left</b> at this price`
 box.querySelector('.now').innerHTML=both(p,inr)
 box.querySelector('.next').innerHTML=both(+next.price,next.inr)
 bar.setAttribute('aria-valuenow',pct)
 bar.setAttribute('aria-valuetext',`${plural(next.left,'spot')} left at this price`)
 void bar.offsetWidth // start the slide from the last width, not from hidden
 bar.firstChild.style.width=Math.max(4,pct)+'%'
}
const money=n=>'$'+Math.round(n).toLocaleString('en-US')
const plural=(n,unit)=>n+' '+unit+(n===1?'':'s')
const wait=d=>d<1?plural(Math.ceil(d*24),'hour'):d<60?plural(Math.ceil(d),'day'):d<730?plural(Math.round(d/30),'month'):+(d/365).toFixed(1)+' years'
on.onchange=()=>document.querySelectorAll('[data-price]').forEach(row=>{
 const p=+row.dataset.price, extra=p*.15
 row.querySelector('.use').innerHTML=on.checked?`${money(p+extra)} <b>+${money(extra)}</b>`:money(p)
 row.querySelector('.back').textContent=on.checked?wait(price/(extra/30)):'—'
})
on.onchange() // browsers may restore the switch on reload
live()
setInterval(()=>{if(!document.hidden)live()},30000) // the API caches for 30 s, so polling faster shows nothing new
document.addEventListener('visibilitychange',()=>{if(!document.hidden)live()})
// Hash clicks and Back/Forward. The browser often restores the hash and leaves
// scroll at the top, and a second click on that same link then does nothing.
if('scrollRestoration' in history)history.scrollRestoration='manual'
function hashId(value){
 const raw=(value??location.hash).replace(/^#/,'')
 if(!raw)return ''
 try{return decodeURIComponent(raw)}
 catch{return null}
}
function scrollToHash(behavior){
 const reducedMotion=matchMedia('(prefers-reduced-motion: reduce)').matches
 const motion=behavior||(reducedMotion?'auto':'smooth')
 const id=hashId()
 if(id==null)return
 if(!id){window.scrollTo({top:0,behavior:motion});return}
 document.getElementById(id)?.scrollIntoView({block:'start',behavior:motion})
}
function followHash(){
 scrollToHash('auto')
 requestAnimationFrame(()=>scrollToHash('auto'))
 setTimeout(()=>scrollToHash('auto'),60)
}
document.addEventListener('click',event=>{
 const link=event.target.closest('a[href^="#"]')
 if(!link||event.button!==0||event.metaKey||event.ctrlKey||event.shiftKey||event.altKey)return
 const id=hashId(link.getAttribute('href'))
 if(id==null||id&&!document.getElementById(id))return
 event.preventDefault()
 const next=id?'#'+id:''
 if(location.hash!==next)history.pushState(null,'',next||location.pathname+location.search)
 scrollToHash()
})
addEventListener('popstate',followHash)
addEventListener('hashchange',followHash)
if(location.hash)followHash()
// Follow-along Buy button once the hero button has scrolled away.
// It steps aside at the footer, which has its own Buy link, so it never covers the last links.
let heroGone=false, footerShown=false
const floatBuy=()=>$('.float').classList.toggle('show',heroGone&&!footerShown)
new IntersectionObserver(([e])=>{heroGone=!e.isIntersecting&&e.boundingClientRect.top<0;floatBuy()}).observe($('.actions'))
new IntersectionObserver(([e])=>{footerShown=e.isIntersecting;floatBuy()}).observe($('footer'))
$('#copy').onclick=async()=>{
 const b=$('#copy')
 try{await navigator.clipboard.writeText($('#setup-prompt').textContent);b.textContent='Copied'}
 catch{b.textContent='Select the text to copy'}
 setTimeout(()=>b.textContent='Copy',2000)
}

