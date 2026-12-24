{
const $=id=>document.getElementById(id);
/* state: [label, tone, value]  tone: ok warn bad n.  value: money or access level, used by the way-back check.
   transition: [from, to, label, who, flags]  who: you | agent | auto.  flags: m moves money, r someone could regret it, o one-way door, t time-limited */
const MACHINES=[
 {id:'cs',title:'Change',sub:'The unit of undo. Yours and an agent’s are the same object, undone the same way.',
  states:{Applied:['Applied','ok',1],Undone:['Undone','n',0],Resolve:['Choose how to undo','warn',1],Queued:['Waiting to send','warn',1],Discarded:['Discarded','n',0]},
  tr:[['[*]','Applied','you or agent · make a change','agent','m'],['[*]','Queued','you · make a change on an offline phone','you','m'],
   ['Queued','Applied','auto · sent when back online','auto',''],['Queued','Discarded','you · discard it','you','m'],['Discarded','Queued','you · bring it back, until the phone syncs','you','m'],
   ['Applied','Undone','you or agent · undo','you','m'],['Applied','Resolve','you · undo, later changes depend on it','you',''],['Resolve','Undone','you · undo them too, or add a balancing change','you','m'],['Resolve','Applied','you · keep it','you',''],['Undone','Applied','you or agent · redo','you','m']],
  guar:['Every change, from the app or through MCP, is a change set with its inverse stored. History shows them all the same way.','An undo is a change, not a deletion, so every undo can be redone.','An undo that later changes depend on never fails quietly: you choose to undo those too, add a balancing change, or keep it.','A change made offline waits on the phone and is visible in History as Waiting to send until it goes.','A retried call applies once, because each write carries an idempotency key.']},
 {id:'tx',title:'Transaction',sub:'Entered by you, by an agent, or on a phone with no signal.',
  states:{Uncleared:['Uncleared','n',1],Cleared:['Cleared','ok',1],Reconciled:['Reconciled, locked','ok',1],Fix:['Needs a fix','warn',1],Deleted:['Deleted','bad',0]},
  tr:[['[*]','Uncleared','you or agent · add','agent','m'],['[*]','Fix','auto · an offline add conflicts when sent','auto',''],['Fix','Uncleared','you · choose what to keep','you',''],['Fix','Deleted','you · discard','you','m'],
   ['Uncleared','Cleared','you · mark cleared','you','r'],['Cleared','Uncleared','you · unmark','you','r'],['Cleared','Reconciled','you · reconcile','you','r'],['Reconciled','Cleared','you · unlock, asked once','you','r'],
   ['Uncleared','Deleted','you or agent · delete','you','m'],['Cleared','Deleted','you or agent · delete','you','m'],['Deleted','Uncleared','you · restore, within 30 days','you','mt']],
  guar:['Delete is soft. Restore works for 30 days from History or the register’s Deleted filter.','Reconciled is locked, not frozen. Unlock asks once, says what it does to the reconciled balance, and is logged.','Needing a category is a flag, not a state, so Home never shows an item you cannot clear.','A conflict when an offline add is sent shows on Home as a fix; it is never dropped quietly.']},
 {id:'rec',title:'Reconcile',sub:'Matching an account to the real balance. Nothing changes until Confirm.',
  states:{Enter:['Enter the real balance','n',0],Match:['It matches','ok',0],Differs:['It differs','warn',0],Adjust:['Adjustment ready','warn',0],Locked:['Reconciled','ok',1]},
  tr:[['[*]','Enter','you · start','you',''],['Enter','Match','auto · balance matches','auto',''],['Enter','Differs','auto · balance differs','auto',''],['Differs','Enter','you · fix transactions, check again','you',''],['Differs','Adjust','you · add an adjustment','you',''],['Adjust','Differs','you · remove the adjustment','you',''],
   ['Match','Locked','you · confirm','you','m'],['Adjust','Locked','you · confirm','you','m'],['Locked','Enter','you · undo the reconcile','you','m'],
   ['Enter','[*]','you · cancel','you',''],['Match','[*]','you · cancel','you',''],['Differs','[*]','you · cancel','you',''],['Adjust','[*]','you · cancel','you','']],
  guar:['Cancel works at every step before Confirm, and nothing has changed by then.','A balance that differs has two ways forward: fix transactions and check again, or add an adjustment.','Undo of a reconcile unlocks the transactions and removes the adjustment in one step.']},
 {id:'goal',title:'Goal',sub:'A category with an amount and a date. It works out what it needs each month.',
  states:{OnTrack:['On track','ok',1],Behind:['Behind this month','warn',1],Reached:['Reached','ok',1],Paused:['Paused','n',1],Spent:['Spent','n',0],Archived:['Archived','n',0]},
  tr:[['[*]','OnTrack','you or agent · add a goal with an amount and a date','agent',''],['OnTrack','Behind','auto · a new month starts, its amount not yet assigned','auto',''],
   ['Behind','OnTrack','you or agent · fund this month','agent','m'],['Behind','OnTrack','you · move the date or lower the amount','you','r'],
   ['OnTrack','OnTrack','you · change the amount or date, the monthly amount is worked out again','you','r'],['OnTrack','Reached','auto · what is saved reaches the amount','auto',''],
   ['Reached','OnTrack','you · raise the amount','you','r'],['Reached','Spent','you · spend it, recorded against the goal','you','m'],['Spent','OnTrack','you · undo the purchase, or set a new amount','you','m'],
   ['OnTrack','Paused','you · pause','you','r'],['Behind','Paused','you · pause','you','r'],['Paused','OnTrack','you · resume','you',''],
   ['Spent','Archived','you · archive the category','you','r'],['Archived','Spent','you · bring it back from archived','you',''],['OnTrack','[*]','you · remove the goal, the money stays','you','']],
  guar:['The monthly amount is worked out again each month from what is left and the months to go, so a missed month never needs fixing by hand.','Pausing asks for nothing and moves nothing; what is saved stays in the category.','Changing the amount or the date shows the new monthly amount before you save, and the change can be undone.','Removing a goal removes the target, never the money.']},
 {id:'loan',title:'Loan',sub:'An account with its terms, paid from a budget category. Money you lent works the same way, the other way round.',
  states:{Owing:['Owing','n',1],Due:['Payment due','warn',1],PaidOff:['Paid off','ok',0],Closed:['Closed','n',0]},
  tr:[['[*]','Owing','you · add a loan with its balance, rate and payment','you',''],['Owing','Due','auto · the payment day comes','auto',''],
   ['Due','Owing','you or agent · record the payment, a transfer from a budget account','agent','m'],['Due','Owing','you · pay a different amount, or skip this month','you','r'],
   ['Owing','Owing','auto · interest is added on the 1st','auto',''],['Owing','Owing','you · make an extra payment','you','m'],['Owing','Owing','you · change the payment, the payoff date is worked out again','you','r'],
   ['Owing','PaidOff','auto · the balance reaches zero','auto',''],['PaidOff','Owing','you · undo the last payment','you','m'],['PaidOff','Closed','you · close the account','you','r'],['Closed','PaidOff','you · reopen','you','']],
  guar:['A payment is a transfer from a budget account, taken from the loan’s category, so the budget always knows where the money went.','Interest is added by the app on the 1st from the rate you entered, and shows in the register like any other line.','Paying more shows the new payoff date and the interest saved before anything changes.','A payment larger than the balance is refused, with the exact amount that would finish it.','What a friend pays back on money you lent goes to Ready to assign.']},
 {id:'conn',title:'Connected app',sub:'How an agent gets in. The consent page is the only screen it ever causes.',
  states:{Consent:['Consent page','warn','none'],Connected:['Connected','ok','on'],Slowed:['Slowed down','warn','on'],Revoked:['Revoked','bad','none']},
  tr:[['[*]','Consent','agent · asks to connect','agent',''],['Consent','Connected','you · sign in with your passkey, allow','you',''],['Consent','[*]','you · decline','you',''],
   ['Connected','Slowed','auto · over the hourly call limit','auto',''],['Slowed','Connected','auto · after an hour','auto',''],
   ['Connected','Revoked','you · revoke in Settings or with kanz connections revoke','you','ro'],['Slowed','Revoked','you · revoke','you','ro'],['Revoked','Consent','you · connect it again','you','']],
  guar:['Revoke is the one deliberate one-way door: a revoked token may have leaked, so it is never revived. Connecting again goes through a fresh consent.','Everything a revoked app changed stays in History and stays undoable.','The hourly limit starts and ends on its own, so an agent stuck in a loop cannot flood your budget.','Over a per-call limit, the call is refused with a message telling you to make that change in the app.']},
 {id:'auth',title:'Sign-in',sub:'One user, passkeys and a recovery code. Never locked out by mistake.',
  states:{SignedOut:['Signed out','n','out'],SignedIn:['Signed in','ok','in'],Recovering:['Recovering','warn','out']},
  tr:[['[*]','SignedIn','you · first run, add a passkey and save the recovery code','you',''],['SignedOut','SignedIn','you · sign in with a passkey','you',''],['SignedIn','SignedOut','you · sign out','you','r'],
   ['SignedIn','SignedIn','you · add or remove a passkey, never the last one without a recovery code','you','r'],['SignedIn','SignedIn','you · make a new recovery code','you','r'],
   ['SignedOut','Recovering','you · no passkey works','you',''],['Recovering','SignedIn','you · recovery code, then a new passkey','you',''],['Recovering','SignedOut','you · cancel','you','']],
  guar:['You cannot remove your last passkey unless a recovery code exists, so a tidy-up cannot lock you out.','The recovery code is shown once at first run and can be replaced while you are signed in.','As a last resort, someone with a shell on the server can run kanz passkey reset. MCP can never touch sign-in.']}
];
const label=(m,s)=>s==='[*]'?'start or end':m.states[s][0];
function analyse(m){
 const S=Object.keys(m.states),out={};S.forEach(s=>out[s]=[]);
 m.tr.forEach(t=>{if(t[0]!=='[*]')out[t[0]].push(t)});
 const dead=S.filter(s=>!out[s].some(t=>t[3]==='you'));
 const agentOnly=S.filter(s=>out[s].length&&out[s].every(t=>t[3]==='agent'));
 const back=[],noback=[];
 m.tr.forEach(t=>{const [a,b,,,fl]=t;if(a==='[*]'||b==='[*]'||!(fl.includes('m')||fl.includes('r')))return;
  const goal=fl.includes('m')?(s=>m.states[s][2]===m.states[a][2]):(s=>s===a);
  if(a===b){back.push({t,path:[]});return}
  const seen=new Set([b]),q=[[b,[]]];let found=null;
  while(q.length){const [s,p]=q.shift();if(goal(s)&&s!==b||goal(s)&&p.length){found=p;break}
   for(const u of out[s]||[]){if(u[1]==='[*]'||u[3]==='agent')continue;if(!seen.has(u[1])){seen.add(u[1]);q.push([u[1],[...p,u]])}}}
  if(found)back.push({t,path:found});else noback.push(t)});
 return {states:S.length,trans:m.tr.length,dead,agentOnly,back,noback,oneway:m.tr.filter(t=>t[4].includes('o')),timed:m.tr.filter(t=>t[4].includes('t'))};
}
const R=MACHINES.map(analyse);
const tot=R.reduce((a,r)=>({s:a.s+r.states,t:a.t+r.trans,d:a.d+r.dead.length,n:a.n+r.noback.length,o:a.o+r.oneway.length,c:a.c+r.back.length}),{s:0,t:0,d:0,n:0,o:0,c:0});
$('verdict').innerHTML=[
 [tot.s+' / '+tot.t,`states and transitions in ${MACHINES.length} machines`,''],
 [tot.d,tot.d?'dead ends':'dead ends: every state has an exit you can take',tot.d?'':'good'],
 [tot.n,tot.n?'changes with no way back':`changes with no way back: all ${tot.c} risky transitions have one`,tot.n?'':'good'],
 [new Set(R.flatMap(r=>r.oneway.map(t=>t[2].split(' · ')[1].split(' in ')[0]))).size,'deliberate one-way door: revoking a connected app, with a way forward','note']
].map(v=>`<div class="vd ${v[2]}"><b>${v[0]}</b>${v[1]}</div>`).join('');

const P={light:{card:'#FFFFFF',ink:'#37352F',slate:'#5F5E5B',outline:'#A8A29A',ok:['#E3F3EA','#8CCBA8','#166534'],warn:['#FFF4E0','#E3B873','#92400E'],bad:['#FDE8E8','#F3C9C5','#B42318'],n:['#FFFFFF','#A8A29A','#37352F']},
 dark:{card:'#1F1E1C',ink:'#E8E6E1',slate:'#BDBAB3',outline:'#837E75',ok:['#173327','#2F6E52','#7FD3AA'],warn:['#3A2C14','#7A5C24','#F5C66B'],bad:['#3A1F1F','#7E4040','#FCA5A5'],n:['#1F1E1C','#837E75','#E8E6E1']}};
const isDark=()=>{const t=document.documentElement.dataset.theme;return t?t==='dark':matchMedia('(prefers-color-scheme: dark)').matches};
function code(m,pal){const L=['stateDiagram-v2','  direction LR'];
 for(const [k,[l]] of Object.entries(m.states))L.push(`  state "${l}" as ${k}`);
 for(const t of m.tr)L.push(`  ${t[0]} --> ${t[1]}: ${t[2]}`);
 for(const tn of ['ok','warn','bad','n']){const c=pal[tn];L.push(`  classDef ${tn} fill:${c[0]},stroke:${c[1]},color:${c[2]},stroke-width:1.5px`);
  const ks=Object.keys(m.states).filter(k=>m.states[k][1]===tn);if(ks.length)L.push(`  class ${ks.join(',')} ${tn}`)}
 return L.join('\n')}

const esc=s=>String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
$('machines').innerHTML=MACHINES.map((m,i)=>{const r=R[i];
 const checks=[
  [r.dead.length?'n':'y',r.dead.length?`Dead ends: ${r.dead.map(s=>label(m,s)).join(', ')}`:`All ${r.states} states have an exit you can take`],
  [r.agentOnly.length?'n':'y',r.agentOnly.length?`Only an agent can leave: ${r.agentOnly.map(s=>label(m,s)).join(', ')}`:'No state waits on an agent alone'],
  [r.noback.length?'n':'y',r.noback.length?`No way back from: ${r.noback.map(t=>t[2]).join('; ')}`:`${r.back.length} risky transition${r.back.length===1?'':'s'}, each with a way back`],
  ...r.oneway.length?[['w',`One-way by design: ${[...new Set(r.oneway.map(t=>t[2].split(' · ')[1].split(' in ')[0]))].join(', ')}; the way forward is to connect it again`]]:[],
  ...r.timed.length?[['w',`Time-limited: ${[...new Set(r.timed.map(t=>t[2].split(' · ')[1]))].join('; ')}`]]:[]
 ];
 const ways=r.back.filter(b=>b.path.length).slice(0,6).map(b=>`<li><span class="mute">${esc(b.t[2].split(' · ')[1])}</span> ← ${b.path.map(u=>esc(u[2].split(' · ')[1])).join(', then ')}</li>`).join('');
 return `<article class="machine" id="m-${m.id}"><header><h3>${m.title}</h3><span class="mute small">${r.states} states · ${r.trans} transitions</span></header><p class="mute" style="margin:0">${m.sub}</p>
  <div class="diagram" id="d-${m.id}" role="img" aria-label="State diagram: ${esc(m.title)}"><pre>${esc(code(m,P.light))}</pre></div>
  <div class="mgrid"><div><h4 style="margin:0 0 6px">What a person can count on</h4><ul class="guar">${m.guar.map(g=>`<li>${g}</li>`).join('')}</ul></div>
  <div><h4 style="margin:0 0 6px">Checked on this page</h4><ul class="checks">${checks.map(c=>`<li><span class="${c[0]}">${c[0]==='y'?'✓':c[0]==='n'?'✗':'!'}</span><span>${c[1]}</span></li>`).join('')}</ul>
  ${ways?`<h4 style="margin:14px 0 6px">Ways back it found</h4><ul class="checks small">${ways}</ul>`:''}</div></div></article>`}).join('');

const rules=[
 ['Every change has Undo in two places','In the notice right after it, and in History for as long as the change log keeps it. Undo always means “take this one back”, never “take back the last thing”.'],
 ['Agents’ changes are undone like yours','History lists every change the same way, so there is nothing separate to review for agents. If an agent got it wrong, Undo is the fix.'],
 ['Destructive means soft, with a date','Deleting a transaction or hiding a category can be restored for 30 days. The restore button says the date.'],
 ['Confirm only what cannot be undone','Revoking a connected app is the one confirmation in the app. Everything else applies at once and offers Undo, because a confirmation people click through protects nobody.'],
 ['Cancel never loses work','Closing Add keeps the draft; leaving a reconcile before Confirm changes nothing; an offline phone keeps its changes until they are sent or discarded.'],
 ['Agents cannot change the rules they follow','Limits live in kanz.toml; sign-in, connections and export are web app only. An agent can be slowed or revoked, but it can never lock you out.']
];
$('flowrules').innerHTML=rules.map(r=>`<div><h3>${r[0]}</h3><p>${r[1]}</p></div>`).join('');

let rc=0,busy=false;
async function render(){if(!window.mermaid||busy)return;busy=true;const dark=isDark(),pal=dark?P.dark:P.light;
 try{window.mermaid.initialize({startOnLoad:false,securityLevel:'strict',theme:'base',fontFamily:'Inter, system-ui, sans-serif',state:{useMaxWidth:false},
  themeVariables:{fontFamily:'Inter, system-ui, sans-serif',fontSize:'14px',primaryColor:pal.card,primaryBorderColor:pal.outline,primaryTextColor:pal.ink,lineColor:pal.slate,textColor:pal.ink,
   labelBackgroundColor:pal.card,edgeLabelBackground:pal.card,transitionColor:pal.slate,transitionLabelColor:pal.slate,stateLabelColor:pal.ink,stateBkg:pal.card,mainBkg:pal.card,background:pal.card,specialStateColor:pal.slate,innerEndBackground:pal.slate,altBackground:pal.card}});
  for(const m of MACHINES){const el=$('d-'+m.id);try{const {svg}=await window.mermaid.render('sm-'+m.id+'-'+(++rc),code(m,pal));el.innerHTML=svg}catch(e){el.innerHTML=`<pre>${esc(code(m,pal))}</pre>`}}
 }finally{busy=false}}
render();
const themeObs=new MutationObserver(render);themeObs.observe(document.documentElement,{attributes:true,attributeFilter:['data-theme']});
matchMedia('(prefers-color-scheme: dark)').addEventListener('change',render);
window.addEventListener('load',render);
}

