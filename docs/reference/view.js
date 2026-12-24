/* ---------- pieces: MoreCode's row, page header, tabs, pills ---------- */
const btn=(a,label,cls='',data='')=>`<button class="k-btn ${cls}" data-a="${a}" ${data}>${label}</button>`;
const ib=(a,ic,label,data='')=>`<button class="k-ib" data-a="${a}" title="${label}" aria-label="${label}" ${data}>${ico(ic,16)}</button>`;
const pill=(t,cls='')=>`<span class="k-pill ${cls}">${t}</span>`;
const chev=open=>`<span class="k-chev">${ico(open?'chevD':'chevR',16)}</span>`;
const canUndo=()=>S.cs.some(y=>y.st==='applied'&&y.ops.length),canRedo=()=>S.redo.length>0;
const undoIcons=()=>ib('undoLast','undo','Undo',canUndo()?'':'disabled')+ib('redoLast','redo','Redo',canRedo()?'':'disabled');
const addBtn=()=>btn('add',ico('plus',16)+' Add transaction','primary');
const amtPill=k=>pill(fm(avail(k)),{ok:'ok',warn:'warn',bad:'bad',zero:''}[tone(k)]);
const plural=(n,one,many)=>`${n} ${n===1?one:many||one+'s'}`;
/* a list row: state, name, muted suffix, facts, amount, end. `sub` is its second line when narrow */
function row(o){return `<tr class="k-lr ${o.cls||''} ${o.open?'on':''}">${o.st!=null?`<td class="st">${o.st}</td>`:''}<td class="nm">${o.a?`<button class="k-rl" data-a="${o.a}" ${o.d||''} ${o.open!=null?`aria-expanded="${!!o.open}"`:''}>${o.n}</button>`:`<span class="k-nm">${o.n}</span>`}${o.suf?`<span class="k-suf ${o.sc||''}">${o.suf}</span>`:''}${o.sub?`<div class="k-s2">${o.sub}</div>`:''}</td>${(o.f||[]).map(x=>Array.isArray(x)?`<td class="nu w">${x[0]}</td>`:`<td class="fa">${x}</td>`).join('')}${o.v!=null?`<td class="nu">${o.v}</td>`:''}${o.en!=null?`<td class="en">${o.en}</td>`:''}</tr>${o.open&&o.body?`<tr class="k-ot"><td colspan="9">${o.body}</td></tr>`:''}`}
const list=(rows,head='',cls='')=>`<div class="k-list ${head?'hd':''}"><table class="k-t ${cls}">${head?`<thead><tr>${head}</tr></thead>`:''}<tbody>${rows}</tbody></table></div>`;
const lab=(name,n,right='')=>`<div class="k-lab"><b>${name}</b>${n?`<span>· ${n}</span>`:''}${right?`<span class="k-r">${right}</span>`:''}</div>`;
const sec=(title,body,right='')=>`<section class="k-sec"><div class="k-sech"><h4 class="k-h2">${title}</h4>${right?`<span class="k-r">${right}</span>`:''}</div>${body}</section>`;
const tabs=(a,opts,cur)=>`<div class="k-tabs" role="group">${opts.map(([v,l,n])=>`<button data-a="${a}" data-v="${v}" aria-pressed="${cur===v}">${l}${n?` ${n}`:''}</button>`).join('')}</div>`;
const nums=a=>`<ul class="k-line">${a.filter(Boolean).map(x=>Array.isArray(x)?`<li class="${x[1]}">${x[0]}</li>`:`<li>${x}</li>`).join('')}</ul>`;
const up=(label,a,d='')=>`<button class="k-up" data-a="${a}" ${d}>${ico('chevL',16)} ${label}</button>`;
/* the page header: one muted line, the title, its one green button, the line of numbers */
function head(m,f,o){const sub=m==='m'&&S.sub[f];
 const acts=m==='m'?(sub?'':ib('sub','activity','History','data-v="history"')+ib('sub','settings','Settings','data-v="settings"')):(o.undo===false?'':undoIcons())+(o.act||'');
 return `<header>${o.over?`<div class="k-over">${o.over}</div>`:''}<div class="k-hrow"><h3 class="k-h1">${o.t}</h3><div class="k-hact">${acts}</div></div>${o.line?nums(o.line):''}</header>`}
const rtaLine=()=>S.rta<0?[`<b>${fm(-S.rta)}</b> assigned too much`,'bad']:S.rta===0?'Every dirham has a job':[`<b>${fm(S.rta)}</b> ready to assign`,'ok'];
const bar=(p,cls='')=>`<div class="k-bar"><i class="${cls}" style="width:${Math.max(0,Math.min(100,p))}%"></i></div>`;
const cbar=k=>{const c=S.cats[k];if(avail(k)<0){const have=Math.max(0,c.c+c.a),g=Math.round(have/-c.x*100);return `<div class="k-bar"><i style="width:${g}%;border-radius:0"></i><i class="bad" style="width:${100-g}%;border-radius:0"></i></div>`}return bar(pct(k),c.t.paused?'off':'')};
const inp=(id,k,val,o={})=>`<label class="k-inp ${o.cls||''}">${o.ic?ico(o.ic,15):''}<input id="k-${id}" data-in="${k}" ${o.text?'':'inputmode="decimal"'} placeholder="${o.ph||'0.00'}" value="${esc(val)}" aria-label="${o.l}">${o.text?'':`<span class="k-unit">${o.u||'MAD'}</span>`}</label>`;
const selc=(id,k,opts,cur,l,d='')=>`<span class="k-inp"><select id="k-${id}" data-in="${k}" aria-label="${l}" ${d}>${opts.map(o=>{const [v,t]=Array.isArray(o)?o:[o,o];return `<option value="${esc(v)}" ${v===cur?'selected':''}>${esc(t)}</option>`}).join('')}</select></span>`;
const setRow=(t,note,ctl)=>`<div class="k-set"><div><b>${t}</b>${note?`<span class="k-hint">${note}</span>`:''}</div>${ctl}</div>`;

/* ---------- Home ---------- */
const uncats=()=>S.tx.filter(t=>!t.del&&t.cat===null&&!t.tr&&!t.rtaIn&&!t.adj);
const todoN=()=>uncats().length+overs().length+under().length+toRec().length;
function coverChips(k){const amt=-avail(k),from=allCats().filter(x=>x!==k&&avail(x)>=amt&&!['Bills','Debt'].includes(grpOf(x))).sort((a,b)=>avail(b)-avail(a)).slice(0,3);
 return `<div class="k-col"><span class="k-lbl">Cover ${fm(amt)} from</span><div class="k-acts">${from.map(x=>btn('cover',`${esc(S.cats[x].n)} <span class="k-hint">${fm(avail(x))}</span>`,'sm',`data-from="${x}" data-to="${k}"`)).join('')}</div><p class="k-hint">Left as it is, it comes out of January’s Ready to assign.</p></div>`}
function catPick(t,f){const sug=PAYCAT[t.p],o=[sug,'health','groc'].filter((x,i,a)=>x&&a.indexOf(x)===i);
 return `<div class="k-acts">${o.map(k=>btn('cat',S.cats[k].n,'sm',`data-tx="${t.id}" data-k="${k}"`)).join('')}${selc(f+'-c'+t.id,'txcat',[['','Another category'],...allCats().map(k=>[k,S.cats[k].n])],'','Category for '+esc(t.p),`data-tx="${t.id}"`)}</div>`}
function home(m,f){
 const u=uncats(),ov=overs(),un=under(),rc=toRec(),n=todoN(),o=S.hopen[f],tot=un.reduce((s,k)=>s+need(k),0),can=Math.min(tot,Math.max(0,S.rta));
 const fold=(key,x)=>row(Object.assign({a:'hopen',d:`data-k="${key}"`,open:o===key,en:chev(o===key)},x));
 const todo=(u.length?lab('Needs a category',plural(u.length,'transaction'))+list(u.map(t=>{const w=`${acct(t.acct).n} · ${dayName(t.d).toLowerCase()}`;return fold('u'+t.id,{n:esc(t.p),suf:w,sub:w,v:fm(t.amt),body:catPick(t,f)})}).join(''),'','big'):'')
 +(ov.length?lab('Overspent',plural(ov.length,'category','categories'))+list(ov.map(k=>{const c=S.cats[k],w=`${fm(-c.x)} spent of ${fm(c.c+c.a)}`;return fold('o'+k,{n:c.n,suf:w,sub:w,v:amtPill(k),body:coverChips(k)})}).join(''),'','big'):'')
 +(un.length?lab('Targets to fund',m==='m'&&can>0?un.length:plural(un.length,'category','categories'),can>0?btn('fund',can>=tot?`Fund all, ${fm(tot)}`:`Fund ${fm(can)} of ${fm(tot)}`,'sm'):'')+list(un.map(k=>row({a:'catGo',d:`data-k="${k}"`,n:esc(S.cats[k].n),suf:ttext(k),sub:ttext(k),v:pill(fm(need(k)),'warn'),en:chev()})).join(''),'','big'):'')
 +(rc.length?lab('Reconcile',plural(rc.length,'account'))+list(rc.map(a=>row({a:'recFrom',d:`data-acc="${a.id}"`,n:a.n,suf:`last done ${a.last}`,sub:`Last done ${a.last}`,en:chev()})).join(''),'','big'):'');
 const g=S.goal,gc=S.cats[g],gp=gPct(g);
 return head(m,f,{over:'Tuesday 15 December',t:'Home',act:addBtn(),line:[rtaLine(),n?`<b>${n}</b> to do`:'Nothing to do']})
 +(n?sec('To do',todo):`<div class="k-empty">${ico('check',28)}<b>Nothing needs you</b>Every transaction has a category and every target is funded.</div>`)
 +sec('Goal',`<div class="k-call"><span class="k-tile">${ico('target',20)}</span><div class="k-ct"><b>${esc(gc.n)}</b><span>${fm(avail(g))} of ${fm(gc.t.amt)} · by ${gc.t.date}</span>${bar(gp,'act')}</div><div class="k-acts">${btn('gsel','Open goal','',`data-k="${g}"`)}${btn(m==='m'?'sub':'nav','All goals','','data-v="goals"')}</div></div>`)
 +(S.pins.length?sec('Pinned',list(S.pins.map(k=>row({a:'catGo',d:`data-k="${k}"`,n:esc(S.cats[k].n),suf:stext(k),sub:stext(k),v:amtPill(k),en:chev()})).join(''),'','big')):'')
 +sec('Latest changes',list(S.cs.slice(0,3).map(c=>hRow(c)).join('')),btn(m==='m'?'sub':'nav','All changes','quiet sm','data-v="history"'))}

/* ---------- Budget ---------- */
const openCat=f=>f==='d'?S.sel.d:S.open[f];
function catBody(k,f){const fo=S.form[f],t=S.cats[k].t,txs=S.tx.filter(x=>x.cat===k&&!x.del);
 const src=allCats().filter(x=>x!==k&&avail(x)>0);
 const form=!fo?`<div class="k-acts">${btn('form','Assign','','data-m="assign"')}${btn('form','Move money','','data-m="move"')}${isGoal(k)?btn('gopen','Open goal'):''}${t.loan?btn('acct','Open loan','',`data-acc="${t.loan}"`):''}${btn('pinCat',ico('pin',14)+(S.pins.includes(k)?' Unpin':' Pin to Home'),'quiet')}</div>`
 :`<div class="k-col"><span class="k-lbl">${fo.m==='assign'?`Assign to ${esc(S.cats[k].n)}, from ${fm(S.rta)} ready to assign`:`Move money to ${esc(S.cats[k].n)}`}</span><div class="k-form">${inp(f+'-amt','famt',fo.amt,{l:'Amount'})}${fo.m==='move'?`<span class="k-inp wide"><select id="k-${f}-from" data-in="ffrom" aria-label="Move from"><option value="">From which category?</option><option value="rta" ${fo.from==='rta'?'selected':''}>Ready to assign · ${fm(S.rta)}</option>${src.map(x=>`<option value="${x}" ${fo.from===x?'selected':''}>${esc(S.cats[x].n)} · ${fm(avail(x))}</option>`).join('')}</select></span>`:''}${btn('formSave',fo.m==='assign'?'Assign':'Move')}${btn('formCancel','Cancel','quiet')}</div>${fo.err?`<div class="k-err">${fo.err}</div>`:''}</div>`;
 return `<div class="k-col" style="align-items:stretch;gap:12px"><p class="k-hint">Target: ${ttext(k)}</p>${avail(k)<0?coverChips(k):''}${form}</div>${txs.length?`<div class="k-mini">${txs.map(x=>`<div><span>${esc(x.p)}</span><span class="k-hint">${fd(x.d)} · ${acct(x.acct).n}</span><span class="k-num">${fm(x.amt)}</span></div>`).join('')}</div>`:''}`}
const bfTest=(v,k)=>v==='over'?avail(k)<0:v==='under'?need(k)>0&&avail(k)>=0:v==='money'?avail(k)>0:true;
function budget(m,f){
 const v=S.bf[f]||'all',o=openCat(f),ot=overTotal(),und=under().reduce((s,k)=>s+need(k),0),can=Math.min(und,Math.max(0,S.rta));
 const cnt=x=>allCats().filter(k=>bfTest(x,k)).length;
 const month=`${ib('noop','chevL','Previous month')}<span>December 2026</span>${ib('noop','chevR','Next month')}`;
 const rows=S.groups.map(([g,ks])=>{const vis=ks.filter(k=>bfTest(v,k));if(!vis.length)return '';const cl=S.gc[f+g],sm=fn=>fm(ks.reduce((s,k)=>s+fn(k),0));
  return row({cls:'k-grp',a:'gc',d:`data-g="${g}"`,n:ico(cl?'chevR':'chevD',14)+g,suf:cl?plural(ks.length,'category','categories'):'',sc:'keep',f:['',[sm(k=>S.cats[k].a)],[sm(k=>S.cats[k].x)]],v:sm(avail),en:''}).replace('class="k-rl"',`class="k-rl" aria-expanded="${!cl}"`)
  +(cl?'':vis.map(k=>{const c=S.cats[k],nd=need(k)>0&&avail(k)>=0;return row({cls:'ind',a:'sel',d:`data-k="${k}"`,n:esc(c.n),suf:nd?`${fm(need(k))} more needed`:c.t.paused?'target paused':'',sc:nd?'warn':'',sub:cbar(k)+stext(k),f:[cbar(k),[fm(c.a)],[fm(c.x)]],v:amtPill(k),en:chev(o===k),open:o===k,body:catBody(k,f)})}).join(''))}).join('');
 return head(m,f,{over:month,t:'Budget',act:addBtn(),line:[rtaLine(),`<b>${fm(assignedNow())}</b> assigned`,`<b>${fm(spentNow())}</b> spent`,ot?[`<b>${fm(ot)}</b> overspent`,'bad']:'']})
 +`<div class="k-tool">${tabs('bf',[['all','All'],['over','Overspent',cnt('over')],['under','Underfunded',cnt('under')],['money','Money available',cnt('money')]],v)}<span class="k-r">${can>0?btn('fund',m==='m'?'Fund targets':`Fund targets, ${fm(can)}`,'sm'):''}${ot&&S.rta>=ot?btn('coverAll','Cover overspending','sm'):''}</span></div>`
 +(rows?list(rows,'<th>Category</th><th></th><th class="nu">Assigned</th><th class="nu">Activity</th><th class="nu">Available</th><th></th>'):`<div class="k-empty">${ico('check',28)}<b>No category here</b>Choose All to see every category.</div>`)}

/* ---------- transactions ---------- */
const clrDot=t=>t.cl==='r'?`<span class="k-lock" title="Reconciled and locked">${ico('lock',16)}</span>`:`<button class="k-dot ${t.cl==='c'?'done':'todo'}" data-a="clr" data-tx="${t.id}" title="${t.cl==='c'?'Cleared':'Not cleared yet'}" aria-label="${esc(t.p)}: ${t.cl==='c'?'cleared, mark uncleared':'uncleared, mark cleared'}">${t.cl==='c'?ico('check',11):''}</button>`;
const isUncat=t=>t.cat===null&&!t.tr&&!t.rtaIn&&!t.adj;
const catPill=t=>isUncat(t)?pill('Needs a category','warn'):t.cat?pill(esc(S.cats[t.cat].n),'cat'):pill(catLabel(t));
const money=v=>v>0?`<span class="k-in-pos">+${fm(v)}</span>`:fm(v);
function txRow(t,f,acc){const o=S.txo[f]===t.id;
 const body=t.cl==='r'&&!isUncat(t)?'<p class="k-hint">Locked by a reconciliation. To change it, undo that reconciliation in History.</p>':`<div class="k-col">${isUncat(t)?catPick(t,f):''}${t.cl==='r'?'<p class="k-hint">Locked by a reconciliation, so only its category can change.</p>':''}<div class="k-acts" ${t.cl==='r'?'hidden':''}>${btn('clr',t.cl==='u'?'Mark cleared':'Mark uncleared','sm',`data-tx="${t.id}"`)}${btn('del','Delete','sm danger',`data-tx="${t.id}"`)}</div></div>`;
 return row({st:clrDot(t),a:'txo',d:`data-tx="${t.id}"`,n:esc(t.p),suf:esc(t.m||''),sub:`${catPill(t)}${acc?' '+acct(t.acct).n:''}`,f:[catPill(t),...(acc?[acct(t.acct).n]:[])],v:money(t.amt),en:chev(o),open:o,body})}
function byDay(l,f,acc){const days=[...new Set(l.map(t=>t.d))].sort((a,b)=>b-a);
 return days.map(d=>lab(dayName(d),'')+list(l.filter(t=>t.d===d).map(t=>txRow(t,f,acc)).join(''),'','tx')).join('')||(acc?`<div class="k-empty">${ico('search',28)}<b>No transactions match</b>Clear the search or the filters.</div>`:`<div class="k-empty">${ico('receipt',28)}<b>No transactions yet</b>What you add to this account shows here.</div>`)}
const balLine=(cb,wb)=>[`<b>${fm(cb)}</b> cleared`,`<b>${fm(r2(wb-cb))}</b> not cleared yet`,`<b>${fm(wb)}</b> working balance`];
function spend(m,f){const q=(S.q[f]||'').trim().toLowerCase(),fa=S.fa[f]||'',fc=S.fc[f]||'',on=S.accts.filter(a=>a.on);
 const l=S.tx.filter(t=>!t.del&&acct(t.acct).on&&(!fa||t.acct===fa)&&(!fc||(fc==='none'?isUncat(t):t.cat===fc))&&(!q||(t.p+' '+(t.m||'')+' '+(catLabel(t)||'')).toLowerCase().includes(q)));
 return head(m,f,{t:'Spending',act:addBtn(),line:balLine(on.reduce((s,a)=>s+cleared(a.id),0),on.reduce((s,a)=>s+a.b,0))})
 +`<div class="k-filt">${inp(f+'-q','q',S.q[f]||'',{ic:'search',text:1,ph:'Search payee, memo or category',l:'Search transactions'})}${selc(f+'-fa','fa',[['','Account'],...on.map(a=>[a.id,a.n])],fa,'Account')}${selc(f+'-fc','fc',[['','Category'],['none','Needs a category'],...allCats().map(k=>[k,S.cats[k].n])],fc,'Category')}</div>`+byDay(l,f,1)}

/* ---------- accounts ---------- */
function recBar(f){const r=S.rc[f],a=acct(S.af[f]),cb=cleared(S.af[f]);if(!r)return '';
 const n=S.tx.filter(t=>t.acct===S.af[f]&&!t.del&&t.cl==='c').length,X=btn('recCancel','Cancel','quiet');
 const [t,h,b]=r.step==='enter'?[`What is really in ${a.n}?`,`The app has ${fm(cb)} cleared.`,`<div class="k-form">${inp(f+'-rec','rec',r.val,{l:'Real balance',ph:fm(cb)})}${btn('recCheck','Check')}${X}</div>${r.err?`<div class="k-err">${r.err}</div>`:''}`]
 :r.step==='match'?[`It matches: ${fm(r.v)}`,`Confirm to lock ${plural(n,'cleared transaction')}. History can undo it.`,`<div class="k-acts">${btn('recConfirm','Confirm and lock')}${btn('recBack','Back')}${X}</div>`]
 :r.step==='differs'?[`It differs by ${fm(r.diff)}`,`You have ${fm(r.v)}; the app has ${fm(cb)} cleared. Look for a missing or wrong transaction, or add an adjustment.`,`<div class="k-acts">${btn('recBack','Check again')}${btn('recAdjust','Add an adjustment')}${X}</div>`]
 :[`Adjustment of ${fm(r.diff)}`,'It goes to Ready to assign and is locked with the rest. Undo removes it again.',`<div class="k-acts">${btn('recConfirm','Confirm and lock')}${btn('recUnadjust','Remove adjustment')}${X}</div>`];
 return `<div class="k-call" style="margin-top:16px"><div class="k-ct"><b>${t}</b><span>${h}</span></div>${b}</div>`}
const aRow=a=>row({st:`<span class="k-icn">${ico(ACI[a.ty],16)}</span>`,a:'acct',d:`data-acc="${a.id}"`,n:a.n,suf:a.loan?loanLine(a):'',sub:a.loan?loanLine(a):'',v:fm(a.b),en:chev()});
function acctList(m,f){const live=S.accts.filter(a=>!a.closed),own=live.filter(a=>a.b>0).reduce((s,a)=>s+a.b,0),owe=live.filter(a=>a.b<0).reduce((s,a)=>s-a.b,0),closed=S.accts.filter(a=>a.closed),A=live.filter(a=>a.on),B=live.filter(a=>!a.on);
 return head(m,f,{t:'Accounts',line:[`<b>${fm(own-owe)}</b> net worth`,`<b>${fm(own)}</b> owned`,`<b>${fm(owe)}</b> owed`]})+'<div style="height:8px"></div>'+lab('In the budget',plural(A.length,'account'))+list(A.map(aRow).join(''))+(B.length?lab('Loans',plural(B.length,'account'))+list(B.map(aRow).join('')):'')
 +(closed.length?lab('Closed','')+list(closed.map(a=>row({n:a.n,sub:'Kept for the record',en:btn('areopen','Reopen','sm',`data-acc="${a.id}"`)})).join('')):'')+`<div style="margin-top:14px">${btn('noop',ico('plus',15)+' Add account or loan')}</div>`}
function accounts(m,f){
 if(m==='m'&&S.sub[f]!=='acct')return acctList(m,f);
 const a=acct(S.af[f]);if(a.loan)return loanView(m,f);
 const rec=S.rc[f]?'':btn('rec','Reconcile');
 return head(m,f,{over:m==='m'?up('Accounts','subBack'):'',t:a.n,act:rec+addBtn(),line:balLine(cleared(a.id),a.b)})+(m==='m'&&rec?`<div style="margin-top:12px">${rec}</div>`:'')+recBar(f)+'<div style="height:8px"></div>'+byDay(S.tx.filter(t=>t.acct===a.id&&!t.del),f,0)}

/* ---------- goals ---------- */
const isGoal=k=>['by','y'].includes(S.cats[k].t.k);
const goalKeys=()=>allCats().filter(isGoal);
const goalStatus=k=>{const c=S.cats[k];if(c.t.paused)return ['Paused',''];if(avail(k)>=c.t.amt)return ['Reached','ok'];if(need(k)>0)return ['Behind','warn'];return ['On track','ok']};
const gPct=k=>Math.max(0,Math.min(100,Math.round(avail(k)/S.cats[k].t.amt*100)));
const DATES=(()=>{const o=[];for(let y=2027;y<=2030;y++)for(const m of MN)o.push(m+' '+y);return o})();
const pmFor=(amt,date,c)=>Math.max(0,Math.ceil((amt-c)/monthsLeft(date)));
function goals(m,f){const ks=goalKeys(),saved=ks.reduce((s,k)=>s+Math.max(0,avail(k)),0),tgt=ks.reduce((s,k)=>s+S.cats[k].t.amt,0),pm=ks.reduce((s,k)=>s+pmOf(k),0),g=S.gnew[f];
 const form=g?`<div class="k-call" style="margin-top:16px"><div class="k-col" style="width:100%"><b>New goal</b><div class="k-form">${inp(f+'-gn','gn',g.n,{text:1,ph:'Name, like a new laptop',l:'Goal name',cls:'wide'})}${inp(f+'-ga','ga',g.amt,{l:'Goal amount'})}${selc(f+'-gd','gd',DATES,g.date,'Goal date')}${btn('gnewSave','Add goal')}${btn('gnewCancel','Cancel','quiet')}</div>${g.err?`<div class="k-err">${g.err}</div>`:num(g.amt)>0?`<p class="k-hint">That is ${fm(pmFor(num(g.amt),g.date,0))} a month, starting this month.</p>`:''}</div></div>`:'';
 return head(m,f,{over:m==='m'?up('Home','subBack'):'',t:'Goals',act:g?'':btn('gnew',ico('plus',16)+' New goal','primary'),line:[`<b>${fm(saved)}</b> saved of ${fm(tgt)}`,`<b>${fm(pm)}</b> a month for all of them`]})+form+'<div style="height:12px"></div>'
 +list(ks.map(k=>{const c=S.cats[k],[st,tn]=goalStatus(k),b=bar(gPct(k),c.t.paused?'off':''),pmt=c.t.paused?'paused':fm(pmOf(k))+' a month';return row({a:'gsel',d:`data-k="${k}"`,n:esc(c.n),sub:b+`${fm(avail(k))} of ${fm(c.t.amt)} · ${pmt}`,f:[b,[`${fm(avail(k))} <span class="k-hint">of ${fm(c.t.amt)}</span>`],c.t.date,[pmt]],v:pill(st,tn),en:chev()})}).join(''),'<th>Goal</th><th></th><th class="nu">Saved</th><th>By</th><th class="nu">Needs</th><th class="nu">Status</th><th></th>')
 +(m==='m'&&!g?`<div style="margin-top:14px">${btn('gnew',ico('plus',16)+' New goal','primary')}</div>`:'')}
function goalDetail(m,f){const k=S.gs[f],c=S.cats[k],t=c.t,g=S.ged[f]||{amt:String(t.amt),date:t.date},[st,tn]=goalStatus(k);
 const left=Math.max(0,t.amt-avail(k)),pace=c.a>0?Math.ceil(left/c.a):null,na=num(g.amt),changed=(na!==t.amt||g.date!==t.date)&&na>0,nd=need(k),can=Math.min(nd,Math.max(0,S.rta));
 const fund=nd>0&&can>0?btn('gfund',`Fund this month, ${fm(can)}`,'primary'):'';
 return head(m,f,{over:m==='m'?up(S.gfrom&&S.gfrom[f]==='goals'?'Goals':'Back','subBack'):up('Goals','nav','data-v="goals"'),t:esc(c.n),act:fund,line:[`<b>${fm(avail(k))}</b> saved of ${fm(t.amt)}`,`<b>${fm(left)}</b> to go`,pill(st,tn)]})
 +`<div style="margin:18px 0 10px">${bar(gPct(k),t.paused?'off':'')}</div><p class="k-hint">${t.paused?'Paused: nothing is asked for it, and what is saved stays put.':left<=0?'Reached. Spend from it when the time comes.':`${fm(pmOf(k))} a month gets you there by ${t.date}.${pace?` At this month’s ${fm(c.a)}, you get there by ${mLabel(pace)}.`:''}`}</p>`
 +(m==='m'&&fund?`<div style="margin-top:12px">${fund}</div>`:'')
 +sec('Change the goal',setRow('Amount','',inp(f+'-gea','gea',g.amt,{l:'Goal amount'}))+setRow('By','',selc(f+'-ged','ged',DATES,g.date,'Goal date'))+`<div class="k-set"><div><span class="k-hint">${changed?`<b>${fm(pmFor(na,g.date,c.c))}</b> a month instead of ${fm(pmOf(k))}.`:'Change either one to see the new monthly amount.'}</span></div><div class="k-acts">${btn('gsave','Save changes','',changed?'':'disabled')}</div></div>`)
 +`<div class="k-acts" style="margin-top:16px">${btn('gpause',t.paused?'Resume goal':'Pause goal')}${btn('catGo','Open in Budget','quiet',`data-k="${k}"`)}</div>`}

/* ---------- loans ---------- */
function payoff(B,rate,P){let b=B,n=0,int=0;const r=rate/1200;if(P<=b*r+0.005)return null;while(b>0.005&&n<720){const i=b*r;int+=i;b=b+i-P;n++}return {n,int:r2(int)}}
const loanLine=a=>{const l=a.loan;if(l.kind==='lent')return `${l.who} owes you`;if(l.kind==='flex')return `No interest · pay off by ${S.cats[l.cat].t.date}`;const p=payoff(-a.b,l.rate,l.pay);return `${l.rate}%${p?' · paid off '+mLabel(p.n):''}`};
function loanView(m,f){const a=acct(S.af[f]),l=a.loan,owe=Math.abs(a.b),paid=l.orig-owe,pc=Math.round(paid/l.orig*100),lent=l.kind==='lent',cat=l.cat?S.cats[l.cat]:null,P=S.lp[f],done=owe<0.005;
 const pay=!P&&!done?btn('lpayOpen','Record a payment','primary'):'';
 const form=P?`<div class="k-call" style="margin-top:16px"><div class="k-col" style="width:100%"><b>Record a payment</b><div class="k-form">${inp(f+'-lpa','lpa',P.amt,{l:'Amount'})}<span class="k-lbl">${lent?'into':'from'}</span>${selc(f+'-lpf','lpf',S.accts.filter(x=>x.on&&!x.closed).map(x=>[x.id,`${x.n} · ${fm(x.b)}`]),P.from,'Account').replace('k-inp','k-inp wide')}${btn('lpaySave','Record')}${btn('lpayCancel','Cancel','quiet')}</div>
  <p class="k-hint">${lent?'The money goes to Ready to assign.':`A transfer, taken from ${esc(cat.n)}.${S.tx.some(t=>t.acct===a.id&&t.tr&&t.amt>0&&!t.del)?' This month’s payment is already recorded, so this one is extra.':''}`}</p>${!lent&&num(P.amt)>avail(l.cat)?`<p class="k-hint warn">${esc(cat.n)} has ${fm(avail(l.cat))}. The payment still goes through, and the category is overspent until you cover it.</p>`:''}${P.err?`<div class="k-err">${P.err}</div>`:''}</div></div>`:'';
 const V=x=>`<span class="k-v k-num">${x}</span>`,ex=num(S.lex[f]||'');
 let plan='';
 if(done)plan=sec(lent?'Paid back in full':'Paid off',`<p class="k-hint">Close the account to keep it out of the way. It stays in History and can be reopened.</p><div style="margin-top:10px">${btn('aclose','Close account')}</div>`);
 else if(l.kind==='amort'){const b=payoff(owe,l.rate,l.pay),alt=ex>0?payoff(owe,l.rate,l.pay+ex):null;
  plan=sec('Payoff plan',setRow('Payment',`On the ${l.day}th, from ${esc(cat.n)}`,V(fm(l.pay)+' a month'))+setRow('Interest','Added on the 1st',V(l.rate+'% a year'))+(b?setRow('Paid off',`${b.n} payments, ${fm(b.int)} of interest still to pay`,V(mLabel(b.n))):'')+setRow('Pay more each month','See what it would change',inp(f+'-lex','lex',S.lex[f]||'',{l:'Extra each month',ph:'500'}))
  +(alt&&b?`<div class="k-call" style="margin-top:12px"><div class="k-ct"><b>Paid off ${mLabel(alt.n)}, ${plural(b.n-alt.n,'month')} sooner</b><span>${fm(b.int-alt.int)} less interest, at ${fm(l.pay+ex)} a month</span></div>${btn('lsetpay','Make it my payment','',`data-v="${l.pay+ex}"`)}</div>`:''))}
 else if(l.kind==='flex'){const n=ex>0?Math.ceil(owe/ex):null;
  plan=sec('Plan',setRow('Owed to','',V(l.who))+setRow('Target',`From ${esc(cat.n)}, to finish by ${cat.t.date}`,V(fm(pmOf(l.cat))+' a month'))+setRow('Pay a set amount instead','See when it would end',inp(f+'-lex','lex',S.lex[f]||'',{l:'Amount each month',ph:'3 000'}))+(n?`<div class="k-call" style="margin-top:12px"><div class="k-ct"><b>Done ${mLabel(n)}</b><span>${plural(n,'payment')} of ${fm(ex)}</span></div></div>`:''))}
 const reg=[...S.tx.filter(t=>t.acct===a.id&&!t.del).map(t=>[t.p,fd(t.d),t.amt]),...(l.hist||[]).map(h=>[h[1],fd(h[0][0],h[0][1]),h[2]])];
 return head(m,f,{over:m==='m'?up('Accounts','subBack'):'',t:a.n,act:pay,line:[`<b>${fm(owe)}</b> ${lent?'still owed to you':'still owed'}`,`<b>${fm(paid)}</b> ${lent?'paid back':'paid'} of ${fm(l.orig)}`]})+`<div style="margin:18px 0 12px">${bar(pc)}</div>`+(m==='m'&&pay?pay:'')+form+plan
 +sec('Payments',list(reg.map(r=>row({n:esc(r[0]),sub:r[1],f:[r[1]],v:money(r[2])})).join('')))}

/* ---------- reports: one explorer, drill up and down ---------- */
//@@REPORTS@@
const avgWord=(v,a)=>Math.abs(v-a)<1?'at the average':`${fm(Math.abs(v-a))} ${v>a?'above':'below'} average`;
function explorer(m,f){const R=RX(f),p=R.p,i=R.i,tot=scopeSpend(p,i),avg=avg5(j=>scopeSpend(p,j)),series=MONTHS.map((_,j)=>scopeSpend(p,j));
 const crumbs=p.length?`<nav class="k-crumbs" aria-label="Drill level">${[[],...p.map((_,n)=>p.slice(0,n+1))].map((q,n,a)=>n===a.length-1?`<b>${esc(scopeName(q))}</b>`:`<button data-a="rxup" data-n="${n}">${esc(scopeName(q))}</button>${ico('chevR',14)}`).join('')}</nav>`:'';
 const months=`<div class="k-seg" role="group" aria-label="Month">${MONTHS.map((l,j)=>`<button data-a="rxm" data-i="${j}" aria-pressed="${i===j}">${l}</button>`).join('')}</div>`;
 const hd=`<div class="k-rh"><div><div class="k-fig">${fm(tot)}</div><p class="k-hint">${p.length?'':'All spending, '}${p.length?mName(i):mName(i)} · ${i<5?avgWord(tot,avg):`the average month is ${fm(avg)}`}</p></div>${months}</div>`;
 const ch=colChart([series],MONTHS,{w:chartW(f),h:m==='m'?140:200,avg,sel:i,click:'rxm',label:`${scopeName(p)} by month, July to December`,tip:j=>`${mName(j)}: ${fm(series[j])}`});
 let l;
 if(p.length<2){const kids=(p.length===0?S.groups.map(([g])=>({key:g,n:g,v:grpSpend(g,i),a:avg5(j=>grpSpend(g,j))})):S.groups.find(x=>x[0]===p[0])[1].map(k=>({key:k,n:S.cats[k].n,v:catSpend(k,i),a:avg5(j=>catSpend(k,j))}))).sort((a,b)=>b.v-a.v),mx=Math.max(1,...kids.map(k=>k.v));
  l=list(kids.map(k=>{const b=bar(k.v/mx*100),w=i<5?avgWord(k.v,k.a):`average ${fm(k.a)}`;return row({a:'rxdown',d:`data-k="${esc(k.key)}"`,n:esc(k.n),sub:b+w,f:[b,w,`${tot?Math.round(k.v/tot*100):0}%`],v:fm(k.v),en:chev()})}).join(''),`<th>${p.length?'Category':'Group'}</th><th></th><th>Against the average</th><th>Share</th><th class="nu">Spent</th><th></th>`)}
 else{const tx=txIn(p[1],i);l=lab(MLONG[i],plural(tx.length,'transaction'),btn('catGo','Open in Budget','quiet sm',`data-k="${p[1]}"`))+(tx.length?list(tx.map(t=>row({n:esc(t.p),suf:esc(t.m||''),sub:`${fd(t.d,7+i)} · ${acct(t.acct).n}`,f:[acct(t.acct).n,fd(t.d,7+i)],v:fm(t.amt)})).join('')):'<p class="k-hint" style="padding:8px">Nothing spent here this month.</p>')}
 return crumbs+hd+ch+`<div style="margin-top:20px">${l}</div>`}
function income(m,f){const inc=[...HIST.income,S.tx.filter(t=>!t.del&&t.rtaIn&&!t.adj).reduce((s,t)=>s+t.amt,0)],sp=MONTHS.map((_,i)=>allSpend(i)),left=avg5(i=>inc[i])-avg5(i=>sp[i]);
 const ch=colChart([inc,sp],MONTHS,{w:chartW(f),h:m==='m'?150:210,label:'Income and spending by month',tip:i=>`${mName(i)}: income ${fm(inc[i])}, spending ${fm(sp[i])}`});
 return `<div class="k-rh"><div><div class="k-fig">${fm(Math.abs(left))}</div><p class="k-hint">${left>0?'left over in an average month':'more spent than earned in an average month'}</p></div></div><div class="k-leg"><span><i style="background:var(--s1)"></i>Income</span><span><i style="background:var(--s2)"></i>Spending</span></div>${ch}<div style="margin-top:20px">`
 +list(MONTHS.map((l,i)=>{const d=inc[i]-sp[i];return row({n:MLONG[i],suf:i===5?'so far':'',sub:`${fm(inc[i])} in · ${fm(sp[i])} out`,f:[[fm(inc[i])],[fm(sp[i])]],v:d<0?pill(fm(d),'bad'):fm(d)})}).reverse().join(''),'<th>Month</th><th class="nu">Income</th><th class="nu">Spent</th><th class="nu">Left over</th>')+'</div>'}
function reports(m,f){const v=S.rt[f]||'explore';
 return head(m,f,{t:'Reports',undo:false})+`<div class="k-tool" style="margin-bottom:0">${tabs('rt',[['explore','Spending'],['income','Income and spending']],v)}</div>`+(v==='explore'?explorer(m,f):income(m,f))}

/* ---------- history and settings ---------- */
const TYI={tx:'receipt',budget:'swap',acct:'check'};
function hRow(c){const b=c.st==='applied'&&c.ops.length?btn('undo','Undo','quiet sm',`data-id="${c.id}"`):c.st==='undone'?btn('redo','Redo','quiet sm',`data-id="${c.id}"`):c.st==='queued'?btn('discard','Discard','quiet sm',`data-id="${c.id}"`):'';
 const s={undone:pill('Undone'),queued:pill('Waiting to send','warn'),discarded:pill('Discarded')}[c.st]||'';
 return row({st:`<span class="k-icn">${ico(TYI[c.ty]||'activity',16)}</span>`,n:c.t,suf:c.note||'',sub:`${s} ${c.when}${c.note?' · '+c.note:''}`,f:[s,c.when],en:b})}
function history(m,f){const q=S.cs.filter(c=>c.st==='queued').length,l=S.cs.filter(c=>S.hf==='all'||c.ty===S.hf);
 return head(m,f,{over:m==='m'?up('Back','subBack'):'',t:'History',line:['Every change is here and can be undone. An undo can be redone.']})
 +`<div class="k-tool">${tabs('hf',[['all','All'],['tx','Transactions'],['budget','Budget'],['acct','Accounts']],S.hf)}</div>`
 +(q?`<div class="k-call" style="margin-bottom:12px"><div class="k-ct"><b>${plural(q,'change')} waiting to send</b><span>Saved on this phone</span></div>${btn('online','Back online')}</div>`:'')
 +(l.length?list(l.map(hRow).join('')):'<p class="k-hint">Nothing here yet.</p>')}
function settings(m,f){const V=x=>`<span class="k-v">${x}</span>`,pf=(k,t,opts)=>setRow(t,'',selc(f+k,'pref',opts,S.prefs[k],t,`data-k="${k}"`));
 const S2=(h,b)=>`<section style="margin-top:28px;max-width:720px"><h4 class="k-shead">${h}</h4>${b}</section>`;
 return head(m,f,{over:m==='m'?up('Back','subBack'):'',t:'Settings',undo:false})
 +S2('Budget',setRow('Currency','',V('MAD, Moroccan dirham'))+pf('num','Numbers',['1 234.56','1,234.56','1 234,56'])+pf('date','Dates',['DD/MM/YYYY','YYYY-MM-DD'])+pf('week','Week starts on',['Monday','Sunday','Saturday'])+pf('lang','Language',['English','Français']))
 +S2('Security',setRow('Passkeys','This laptop, your phone',btn('noop','Manage'))+setRow('Recovery code','The way back in if you lose every passkey',pill('Set up','ok')))
 +S2('Connected apps',S.conns.map(c=>setRow(c.n,c.st==='on'?'Last used '+c.used:'Connect it again from the app to use it',c.st==='on'?(S.confirm===c.id?`<div class="k-acts">${btn('revoke','Revoke for good','danger',`data-cn="${c.id}"`)}${btn('revokeKeep','Keep it','quiet')}</div>`:btn('revokeAsk','Revoke','',`data-cn="${c.id}"`)):pill('Revoked'))).join(''))
 +S2('Your data',setRow('Export','One SQLite file on your server',`<div class="k-acts">${btn('noop','JSON')}${btn('noop','CSV')}</div>`))}

/* ---------- add a transaction ---------- */
function pickList(f){const d=S.draft,R=(a,dt,n,sub,v,on)=>row({a,d:dt,n,suf:sub,sub,v:v||'',en:on?`<span class="k-in-pos">${ico('check',16)}</span>`:''});
 if(d.pick==='payee'){const q=d.q.trim().toLowerCase(),ps=Object.keys(PAYCAT).filter(p=>!q||p.toLowerCase().includes(q));
  return inp(f+'-pq','pq',d.q,{ic:'search',text:1,ph:'Shop or person',l:'Payee'})+list((q&&!ps.some(p=>p.toLowerCase()===q)?R('pickPayee',`data-p="${esc(d.q.trim())}"`,`Add “${esc(d.q.trim())}”`,'New payee'):'')+ps.map(p=>R('pickPayee',`data-p="${esc(p)}"`,esc(p),`Usually ${S.cats[PAYCAT[p]].n}`,'',d.payee===p)).join(''))}
 if(d.pick==='cat')return S.groups.map(([g,ks])=>lab(g,'')+list(ks.map(k=>R('pickCat',`data-k="${k}"`,esc(S.cats[k].n),'',amtPill(k),d.cat===k)).join(''))).join('');
 if(d.pick==='acct')return list(S.accts.filter(a=>a.on).map(a=>R('pickAcct',`data-acc="${a.id}"`,a.n,'',fm(a.b),d.acct===a.id)).join(''));
 return list([15,14,13,12,11,10].map(x=>R('pickDay',`data-day="${x}"`,dayName(x),'','',d.day===x)).join(''))}
function addForm(f){const d=S.draft,inc=d.kind==='in',off=S.offline&&f[0]==='p',ph=f!=='d',v=evalExpr(d.expr),eq=hasOp(d.expr)&&Number.isFinite(v)?'= '+fm(v):'MAD';
 const kind=`<div class="k-seg" role="group" aria-label="Kind">${[['out','Spending'],['in','Income']].map(([id,l])=>`<button data-a="kind" data-v="${id}" aria-pressed="${d.kind===id}">${l}</button>`).join('')}</div>`;
 const R=(p,l,val,no)=>`<button class="k-frow" data-a="pick" data-v="${p}" aria-expanded="${d.pick===p}"><span>${l}</span><b class="${val?'':'no'}">${val||no}</b>${ico(d.pick===p?'chevD':'chevR',16)}</button>`;
 const rows=`<div class="k-frows">${R('payee',inc?'From':'Payee',esc(d.payee),inc?'Who paid you':'Shop or person')}${inc?'<div class="k-frow" style="cursor:default"><span>Category</span><b>Ready to assign</b></div>':R('cat','Category',d.cat?esc(S.cats[d.cat].n):'','Choose one')}${R('acct','Account',acct(d.acct).n)}${R('date','Date',dayName(d.day))}<label class="k-frow"><span>Memo</span><input id="k-${f}-dmemo" data-in="dmemo" placeholder="Optional" value="${esc(d.memo)}"></label></div>`;
 const err=S.draftErr?`<div class="k-err">${S.draftErr}</div>`:'',save=btn('save','Save','primary');
 if(!ph)return `<div>${kind}</div>${inp('d-dexpr','dexpr',d.expr,{l:'Amount',u:eq,cls:'k-big'})}<p class="k-hint" style="margin-top:-6px">A sum works too, like 120+35.50</p>${rows}${d.pick?`<div class="k-pick">${pickList(f)}</div>`:''}${err}${save}`;
 const K=[['7'],['8'],['9'],['×','x'],['÷','divide'],['4'],['5'],['6'],['+','plus'],['-','minus'],['1'],['2'],['3'],['=','equal',2],['.'],['0'],['del','back']];
 const nm={'×':'Times','÷':'Divided by','+':'Plus','-':'Minus','=':'Equals',del:'Delete','.':'Decimal point'};
 return `<div class="k-sheet"><div class="k-sh">${d.pick?ib('pick','chevL','Back',`data-v="${d.pick}"`):ib('sheetClose','x','Close')}<b>${d.pick?{payee:inc?'From':'Payee',cat:'Category',acct:'Account',date:'Date'}[d.pick]:'Add transaction'}</b></div>${off?`<div class="k-off">${ico('cloudOff',14)} Offline. Saved here and sent later.</div>`:''}
 <div class="k-sb">${d.pick?pickList(f):`<div class="k-amt ${inc?'in':''}"><div>${d.expr?esc(d.expr.replace(/([+\-×÷])/g,' $1 ')):'<span class="no">0.00</span>'}<i class="k-caret"></i></div><span class="u">${eq}</span></div>${kind}${rows}${err}`}</div>
 ${d.pick?'':`<div class="k-pad">${K.map(([k,ic,span])=>`<button data-a="key" data-k="${k}" class="${ic?'op':''}" ${span?'style="grid-column:span 2"':''} aria-label="${nm[k]||k}">${ic?ico(ic,20):k}</button>`).join('')}${save}</div>`}</div>`}

/* ---------- the jump box (Ctrl K) ---------- */
function jumpHits(){const q=(S.jq||'').trim().toLowerCase(),hit=n=>!q||n.toLowerCase().includes(q);
 return [...S.accts.filter(a=>!a.closed&&hit(a.n)).map(a=>({n:a.n,w:'Account',v:fm(a.b),a:'acct',d:{acc:a.id}})),...allCats().filter(k=>hit(S.cats[k].n)).map(k=>({n:S.cats[k].n,w:'Category',v:fm(avail(k)),a:'catGo',d:{k}}))].slice(0,q?9:6)}
const jump=()=>`<div class="k-scrim" data-a="dlgClose"><div class="k-dlg jump" role="dialog" aria-label="Search">${inp('d-jq','jq',S.jq||'',{ic:'search',text:1,ph:'Go to an account or a category',l:'Go to'})}<div>${jumpHits().map((h,i)=>`<button class="k-jr ${i===(S.ji||0)?'on':''}" data-a="jgo" data-i="${i}"><span>${esc(h.n)}</span><span class="k-hint">${h.w}</span><span class="k-num k-hint">${h.v}</span></button>`).join('')||'<p class="k-hint" style="padding:8px 10px">Nothing has that name.</p>'}</div></div></div>`;

/* ---------- frames ---------- */
function toastHtml(f){const T=S.toast;if(!T||T.f!==f)return '';const l={undiscard:'Undo',undo:'Undo',redo:'Redo'}[T.a];
 return `<div class="k-toast" role="status">${ico('check',16)}<span>${T.text}</span>${l?btn('tact',l,'sm'):''}${ib('tclose','x','Dismiss')}</div>`}
const screen=(v,m,f)=>`<div class="k-page" data-scroll="${f}"><div class="k-in">${({home,budget,spend,accounts,reports,goals,goal:goalDetail,history,settings})[v](m,f)}</div></div>`;
/* Kanz's mark, drawn like MoreCode's: the open frame, an envelope's flap for the prompt, the dot */
const mark=()=>'<svg class="k-mark" viewBox="0 0 64 64" aria-hidden="true"><g transform="translate(7,-1)"><path d="M30 13H16A11 11 0 0 0 5 24V42A11 11 0 0 0 16 53H34A11 11 0 0 0 45 42V31M14 28L25 38L36 28" fill="none" stroke="currentColor" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/><circle cx="42" cy="17" r="6.5" fill="var(--accent)"/></g></svg>';
function desk(){const v=S.v.d,n=todoN(),NAV=[['home','Home','home'],['budget','Budget','budget'],['spend','Spending','receipt'],['goals','Goals','target'],['reports','Reports','chart'],['history','History','activity']];
 const it=(a,d,ic,l,on,x='')=>`<button class="k-it" data-a="${a}" ${d} title="${l}" ${on?'aria-current="page"':''}>${ico(ic,16)}<span>${l}</span>${x}</button>`;
 const at=id=>v==='accounts'&&S.af.d===id;
 return `<div class="k-app"><aside class="k-side"><div class="k-brand">${mark()}<span>Kanz</span></div>
 <button class="k-it k-search0" data-a="jump" title="Search">${ico('search',16)}<span>Search</span><kbd>Ctrl K</kbd></button>
 ${NAV.map(([id,l,ic])=>it('nav',`data-v="${id}"`,ic,l,v===id||(id==='goals'&&v==='goal'),id==='home'&&n?`<b class="k-badge">${n}</b>`:'')).join('')}
 <div class="k-sep">${S.accts.filter(a=>!a.closed).map(a=>it('acct',`data-acc="${a.id}"`,ACI[a.ty],a.n,at(a.id),`<span class="k-num">${fm(a.b)}</span>`)).join('')}${it('noop','','plus','Add account')}</div>
 <div class="k-foot">${it('nav','data-v="settings"','sliders','Settings',v==='settings')}</div></aside>
 <div class="k-main">${screen(v,'d','d')}${S.dlg?'':toastHtml('d')}</div>${S.dlg==='add'?`<div class="k-scrim"><div class="k-dlg" role="dialog" aria-label="Add transaction"><header><h4 class="k-h2">Add transaction</h4>${ib('dlgClose','x','Close')}</header>${addForm('d')}</div></div>`:S.dlg==='jump'?jump():''}</div>`}
function phone(i){const f='p'+i,v=S.v[f],sub=S.sub[f],n=todoN();
 const T=[['home','Home','home'],['budget','Budget','budget'],['spend','Spending','receipt'],['accounts','Accounts','bank'],['reports','Reports','chart']];
 const st=`<div class="k-status"><span>9:41</span>${ico(S.offline?'cloudOff':'wifi',14)}</div>`;
 if(S.sheet[f]==='add')return st+addForm(f)+toastHtml(f);
 const fab=(!sub&&v!=='reports'||sub==='acct'&&!acct(S.af[f]).loan)&&!(S.toast&&S.toast.f===f);
 return st+(S.offline?`<div class="k-off">${ico('cloudOff',14)} Offline. Changes wait on this phone.</div>`:'')+screen(sub&&sub!=='acct'?sub:v,'m',f)+toastHtml(f)+(fab?btn('add',ico('plus',16)+' Add','primary k-fab','aria-label="Add transaction"'):'')
 +`<nav class="k-ptabs" aria-label="App">${T.map(([id,l,ic])=>`<button data-a="nav" data-v="${id}" ${v===id?'aria-current="page"':''}>${ico(ic,18)}<span>${l}</span>${id==='home'&&n?`<b class="k-badge">${n}</b>`:''}</button>`).join('')}</nav>`}
const chartW=f=>f==='d'?Math.max(300,Math.min(880,$('k-desk').clientWidth-($('k-desk').clientWidth<900?56:240)-97)):254;
let shown={};
function draw(){
 const el=document.activeElement,keep=el&&el.id&&el.id.startsWith('k-')?el.id:null,caret=keep&&el.selectionStart!=null?el.selectionStart:null;
 /* a redraw keeps each frame where it was scrolled, unless another screen is open in it */
 const pos={};document.querySelectorAll('[data-scroll]').forEach(e=>pos[e.dataset.scroll]=e.scrollTop);
 const tpos=[...document.querySelectorAll('.k-ps .k-tabs')].map(e=>e.scrollLeft);
 $('k-url').innerHTML=`${ico('lock',12)} kanz.example/${S.v.d==='accounts'?'accounts/'+S.af.d:S.v.d==='goal'?'goals/'+S.gs.d:S.v.d}`;
 $('k-desk').innerHTML=desk();
 for(let i=0;i<6;i++)$('k-p'+i).innerHTML=phone(i);
 document.querySelectorAll('[data-scroll]').forEach(e=>{const f=e.dataset.scroll,key=S.v[f]+'/'+(S.sub[f]||'')+'/'+S.af[f]+'/'+(S.gs[f]||'');if(shown[f]===key)e.scrollTop=pos[f]||0;shown[f]=key});
 const tt2=document.querySelectorAll('.k-ps .k-tabs');if(tt2.length===tpos.length)tt2.forEach((e,i)=>e.scrollLeft=tpos[i]);
 const back=keep&&$(keep);if(back){back.focus({preventScroll:true});if(caret!=null)try{back.setSelectionRange(caret,caret)}catch(e){}}
}
