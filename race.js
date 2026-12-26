(()=>{
const D=window.DATA,$=s=>document.querySelector(s),$$=s=>[...document.querySelectorAll(s)]
const calm=matchMedia('(prefers-reduced-motion:reduce)'),phone=matchMedia('(max-width:820px)')
const LANES=['cargo','sccache','ravust'].map(k=>{const e=$('#lane-'+k);return{e,st:e.querySelector('.st'),bar:e.querySelector('.track i'),line:e.querySelector('.time i'),sec:e.querySelector('.sec')}})
const run=$('#run'),speed=$('#speed'),pace=$('#pace'),verdict=$('#verdict'),sel=$('#jobsel'),three=$('#with-sccache')

// How a number is written and judged. bau.py has the same rules.
const min=n=>{n=Math.round(n);return`${Math.floor(n/60)} min ${String(n%60).padStart(2,'0')} s`}
const say=(n,d)=>d==='disk'?(n>=1000?(n/1024).toFixed(1)+' GB':Math.round(n)+' MB'):n>=300?min(n):(n>=20?Math.round(n):n.toFixed(1).replace(/\.0$/,''))+' s'
const fx=f=>(f>=10?f.toFixed(0):f>=1.095?f.toFixed(1).replace(/\.0$/,''):f.toFixed(2))+'×'
const cmp=(a,b,d)=>{if(Math.abs(a-b)<=a*D.level[0]+1e-9||(d!=='disk'&&Math.abs(a-b)<=D.level[1]+1e-9))return'eq';return a>b?'ok':+(a/b).toFixed(2)<.88?'bad':'am'}
const than=(a,b,d,who)=>{const j=cmp(a,b,d);return j==='eq'?`about the same as ${who}`:d==='disk'?`${Math.abs(Math.round((1-b/a)*100))}% ${j==='ok'?'smaller':'larger'} than with ${who}`:`${fx(a/b)} ${j==='ok'?'faster':'slower'} than ${who}`}

// t is the time inside the race, in seconds (for sizes: megabytes)
let p,d,v,max,fast,real=false,t=0,on=false,last=0,frame=0
const factor=()=>d==='disk'?max/2.5:real?1:fast
const over=()=>t>=max
// the clock stops when the last lane on the screen is done
const pacing=()=>{max=three.checked?Math.max(...v):Math.max(v[0],v[2]);fast=max<=20?1:[2,5,10,20,50,100,200].find(f=>max/f<=16)||500;LANES[1].e.hidden=!three.checked;$('.lanes').classList.toggle('three',three.checked)}

function draw(){
 const end=over()
 LANES.forEach((L,i)=>{const n=v[i],done=t>=n,x=Math.min(t,n)
  L.bar.style.width=(d==='disk'?x/max:x/n)*100+'%';L.line.style.width=d==='disk'?0:x/max*100+'%'
  L.sec.textContent=done?say(n,d):d==='disk'?say(x,d):x>=300?min(x):(factor()>=5&&n>=20?Math.floor(x):x.toFixed(1))+' s'
  L.sec.classList.toggle('long',n>=300&&d!=='disk')
  L.e.className='lane'+(done?' done':'')+(i===2&&done?' '+cmp(v[0],n,d):'')
  L.st.textContent=!on&&!t?'':!done?(d==='disk'?'':'working'):end?(i?than(v[0],n,d,'cargo'):''):d==='disk'?'':`done ${say(Math.max(0,t-n),d)} ago`})
}
function controls(){
 run.textContent=on?'Skip to the end':over()&&t?(d==='disk'?'Show it again':'Run it again'):calm.matches?'Show the result':d==='disk'?'Compare the sizes':'Start the race'
 const f=d!=='disk'&&fast>1&&!calm.matches
 speed.hidden=!f
 speed.textContent=real?`Show it ${fast}× faster`:'Show it in real time'
 pace.textContent=d==='disk'?'Sizes on the disk, no seconds here':!f?'':real?`Real time. The slowest needs ${say(max)}.`:`Shown ${fast}× faster than it was`
}
function result(){
 const[c,s,o]=v,j=cmp(c,o,d)
 let a
 if(d==='disk')a=j==='eq'?'The build folder is about as large as with cargo alone.':`With Ravust the build folder is ${than(c,o,d,'cargo')} alone: ${say(o,d)} instead of ${say(c,d)}.`
 else{
  a=j==='eq'?'Ravust and cargo took about the same time here.':j==='ok'?`Ravust was ${fx(c/o)} faster than cargo and saved you ${say(c-o)}.`:`Cargo alone was faster here: ${say(c)}, and ${say(o)} with Ravust.`
  if(three.checked)a+=` With sccache it was ${say(s)}.`
 }
 verdict.textContent=a
}
function stop(){on=false;cancelAnimationFrame(frame)}
function finish(){stop();t=max;draw();result();controls()}
function tick(now){if(!on)return
 // the clock on the wall, so real time stays real even if the tab was in the background
 t+=(now-last)/1000*factor();last=now
 if(over())return finish()
 draw();frame=requestAnimationFrame(tick)}
function start(){stop();t=0;verdict.textContent='';if(calm.matches)return finish();on=true;last=performance.now();draw();controls();frame=requestAnimationFrame(tick)}

function choose(np,nd,go){
 if(!D.v[np]||!D.v[np][nd])return false
 stop();p=np;d=nd;v=D.v[p][d];t=0;pacing()
 real=false;verdict.textContent=''
 $('#race-t').textContent=D.head[p][0]+': '+D.rows[d][0][0].toLowerCase()+D.rows[d][0].slice(1);$('#race-s').textContent=D.rows[d][2]
 $$('input[name=job]').forEach(e=>{e.checked=e.value===d;e.disabled=!D.v[p][e.value]})
 $$('input[name=project]').forEach(e=>{e.checked=e.value===p;e.disabled=!D.v[e.value][d]})
 sel.value=d;[...sel.options].forEach(o=>o.disabled=!D.v[p][o.value])
 $$('td.now').forEach(e=>e.classList.remove('now'));const c=$(`td [data-race="${p}/${d}"]`);if(c)c.parentNode.classList.add('now')
 draw();controls();if(go)start();return true}
const pick=(np,nd)=>{if(choose(np,nd))history.replaceState(null,'','#'+p+'/'+d)}

$$('input[name=job]').forEach(e=>e.addEventListener('change',()=>pick(p,e.value)))
$$('input[name=project]').forEach(e=>e.addEventListener('change',()=>pick(e.value,d)))
sel.addEventListener('change',()=>pick(p,sel.value))
run.addEventListener('click',()=>on?finish():start())
three.addEventListener('change',()=>{const was=on||t>0;stop();t=0;real=false;verdict.textContent='';pacing();draw();controls();if(was)start()})
speed.addEventListener('click',()=>{real=!real;if(!on&&over())start();controls()})
document.addEventListener('click',e=>{const b=e.target.closest('[data-race]');if(!b)return
 const[a,c]=b.dataset.race.split('/');pick(a,c)
 // on a phone the picker is taller than the screen, so go to the lanes
 ;(phone.matches?$('.ttl'):$('#race')).scrollIntoView({behavior:calm.matches?'auto':'smooth',block:'start'});$('#race-t').focus({preventScroll:true});start()})
calm.addEventListener('change',()=>{if(on&&calm.matches)finish();else controls()})
const fromHash=()=>{const[a,b]=decodeURIComponent(location.hash.slice(1)).split('/');return b&&choose(a,b)}
addEventListener('hashchange',fromHash)
if(!fromHash())choose(...D.start.split('/'))

// The table is one stop for the Tab key; the arrow keys move inside it.
const grid=$$('#all tbody tr:not(.g):not(.nm)').map(r=>[...r.children].slice(1).map(c=>c.querySelector('button')))
grid.flat().forEach(b=>{if(b)b.tabIndex=-1});grid[0].find(Boolean).tabIndex=0
$('#all').addEventListener('keydown',e=>{const s={ArrowLeft:[0,-1],ArrowRight:[0,1],ArrowUp:[-1,0],ArrowDown:[1,0]}[e.key];if(!s)return
 let r=grid.findIndex(x=>x.includes(document.activeElement));if(r<0)return;let c=grid[r].indexOf(document.activeElement)
 e.preventDefault();do{r+=s[0];c+=s[1]}while(grid[r]&&c>=0&&c<grid[r].length&&!grid[r][c]);const n=grid[r]&&grid[r][c]
 if(n){document.activeElement.tabIndex=-1;n.tabIndex=0;n.focus()}})

document.querySelectorAll('[data-copy]').forEach(b=>b.addEventListener('click',async()=>{const c=document.getElementById(b.dataset.copy);let ok=true
 try{await navigator.clipboard.writeText(c.textContent)}catch{const r=document.createRange();r.selectNodeContents(c);const s=getSelection();s.removeAllRanges();s.addRange(r);ok=false}
 b.textContent=ok?'Copied':'Press Ctrl+C';setTimeout(()=>b.textContent='Copy',1800)}))

// Three waits: first cargo's, then Ravust's. They change while they are on the screen.
{const s=$('#gain'),b=$('#gain-pause');let on=true,seen=false,id=0
 const show=x=>s.classList.toggle('before',x),step=x=>{clearTimeout(id);if(!seen||!on||calm.matches)return show(false);show(x);id=setTimeout(()=>step(!x),x?2600:5600)}
 new IntersectionObserver(([e])=>{if(e.isIntersecting!==seen){seen=e.isIntersecting;step(true)}},{threshold:.3}).observe(s)
 b.addEventListener('click',()=>{on=!on;b.textContent=on?'Pause':'Play';step(on)})
 const c=()=>{b.hidden=calm.matches;step(false)};calm.addEventListener('change',c);b.hidden=calm.matches}

// The seven scenes play while they are on the screen. With reduced motion the two still pictures stay.
addEventListener('DOMContentLoaded',()=>{if(!window.SCENES)return
 const small=()=>window.SMALLEST=phone.matches?28:0;small();phone.addEventListener('change',small)
 const seen=new Set,items=$$('.scene').map(f=>({f,k:f.dataset.scene,t:0,go:true}))
 const io=new IntersectionObserver(L=>{L.forEach(x=>{const it=items.find(i=>i.f===x.target);x.isIntersecting?seen.add(it):seen.delete(it)});wake()},{threshold:.35})
 items.forEach(it=>io.observe(it.f))
 const setup=it=>{it.pic=document.createElement('div');it.pic.className='live-pic';it.pic.setAttribute('role','img');it.pic.setAttribute('aria-label',[...it.f.querySelectorAll('img')].map(i=>i.alt).join(' '))
  it.b=document.createElement('button');it.b.type='button';it.b.className='pause';it.b.textContent='Pause'
  it.b.addEventListener('click',()=>{it.go=!it.go;it.b.textContent=it.go?'Pause':'Play';wake()});it.f.append(it.pic,it.b)}
 let id=0,was=0
 const loop=now=>{id=0;if(calm.matches)return items.forEach(i=>{i.f.classList.remove('live');if(i.pic){i.pic.hidden=i.b.hidden=true}})
  const dt=Math.min(.1,(now-was)/1000);if(dt>=.03){was=now;seen.forEach(it=>{if(!it.pic)setup(it);else if(!it.go)return
   it.pic.hidden=it.b.hidden=false;it.f.classList.add('live');it.t=(it.t+dt)%SCENES.LEN[it.k];it.pic.innerHTML=SCENES.frame(it.k,it.t)})}
  if([...seen].some(i=>i.go))id=requestAnimationFrame(loop)}
 const wake=()=>{if(!id)id=requestAnimationFrame(loop)}
 calm.addEventListener('change',wake)})
})()
