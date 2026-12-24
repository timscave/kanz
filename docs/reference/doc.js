{
const esc=s=>String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const $=id=>document.getElementById(id);
const pri=p=>`<span class="pri p${p}">${p}</span>`;
const rows=(id,a)=>{$(id).innerHTML=a.map(r=>`<tr><td class="id">${r[0]}</td><td>${r[1]}</td></tr>`).join('')};

$('decisions').innerHTML=[
 ['Who uses it?','Decided: you alone, with one budget.','No members, roles or invites. Sign-in is a passkey plus a recovery code. Multi-user can come back later as a separate project.'],
 ['Where do agents show up in the app?','Decided: nowhere. They use MCP, which has no screen of its own.','What an agent changes is an ordinary change in History, undone like yours. The only trace is a Connected apps row in Settings, so a leaked token can still be cut off.'],
 ['Do agents ask before acting?','Decided: no approvals. Undo, a never-through-MCP list and per-call limits replace them.','Approvals would bring back an inbox of agent requests, which is the agent UI you don\'t want. Undo already covers mistakes, and the limits catch the large ones.'],
 ['What is it built with?','Decided: Rust for the whole backend, TypeScript for the web app.','Follow MoreCode: axum, rusqlite and rmcp in a Cargo workspace; React, Vite and types generated from OpenAPI in ui/. One binary serves everything.'],
 ['Can the API do what MCP does?','Decided: full parity. One command registry makes both.','Each operation is declared once in Rust. Its HTTP route and its MCP tool are generated from that, with the same name, the same input, the same result and the same limits. A test fails the build if an operation is missing from either.'],
 ['Where does admin work happen?','Decided: an admin CLI on the server, <code>kanz</code>.','Starting the server, tokens, connections, passkey reset, export and integrity checks. It needs a shell on the machine, so none of it is reachable from the network or by an agent.'],
 ['How important is consistency?','Decided: it is a feature, and it is tested.','The same numbers on every screen and device, the same word for a thing in the app, the API, MCP and the CLI, and the same behaviour after every change. See Consistency below.'],
 ['Where does it run, and can cloud agents reach it?','An always-on machine. Only /mcp is public, behind OAuth, through a tunnel.','A laptop server disappears when the lid closes. Cloud agents call from their provider\'s servers, so they need a public door; the app itself stays private.']
].map(d=>`<li><div class="q">${d[0]}</div><div><div class="rec">${d[1]}</div><p>${d[2]}</p></div></li>`).join('');

rows('crates',[
 ['kanz-core','The budget rules, pure: no I/O, no clock, no database. Activity, Available, Ready to Assign, targets, the balance identity. Money is an <code>i64</code> milliunit newtype. Tested with <code>proptest</code> and <code>proptest-state-machine</code>.'],
 ['kanz-store','SQLite through <code>rusqlite</code> (bundled), migrations, the change log and change sets, undo and redo as inverse operations.'],
 ['kanz-commands','The one command layer and its registry: each operation is declared once with its name, input, result and annotations. The API routes and the MCP tools are generated from the registry, and guardrails and limits are checked here, so every door gets them.'],
 ['kanz-api','HTTP with <code>axum</code> 0.8: the web app\'s API, passkey sign-in (WebAuthn), OAuth for MCP, and the OpenAPI document from <code>utoipa</code>.'],
 ['kanz-mcp','MCP with <code>rmcp</code>: the same tools over stdio and over Streamable HTTP at <code>/mcp</code>.'],
 ['kanz','The binary and admin CLI: <code>kanz serve</code>, <code>kanz mcp</code>, and admin commands for tokens, connections, passkeys, export and checks. Command line with <code>clap</code>, settings in <code>kanz.toml</code>.']
]);
rows('front',[
 ['Framework','React 19 with Vite and TypeScript, routes with react-router'],
 ['API client','<code>openapi-fetch</code> with types made by <code>openapi-typescript</code> from the server\'s OpenAPI document, so a change in Rust breaks the TypeScript build, not production'],
 ['Look','MoreCode\'s Paper and Paper Dark theme files and its list, sidebar and settings components; Inter and Fira Code through fontsource, Lucide icons'],
 ['Phone','Responsive layout, installable web app manifest, a service worker and an IndexedDB queue for adding offline'],
 ['Quality','Biome for lint and format, Vitest for units, Playwright for flows at 390 and 1280px'],
 ['Offline numbers (optional)','Compile <code>kanz-core</code> to WebAssembly, so an offline phone shows Available from the same Rust code']
]);
$('lookBody').innerHTML=[
 ['Lists have no box: a rule between rows, and the whole row opens','To-dos, transactions, accounts, goals, loans, reports and history are all the same row'],
 ['Big rows fold open in place','A category shows its target, its actions and its transactions under its own row; so does a to-do'],
 ['One green button per screen','Add transaction, New goal or Record a payment. Everything else is a plain button'],
 ['One line of numbers under the title','Ready to assign, assigned, spent and overspent, once per screen'],
 ['Pills with 4px corners','Blue is a category, green has money, amber needs money, red is overspent'],
 ['The sidebar names every place','Search with Ctrl K, the screens, then your accounts with their balances. There is no top bar'],
 ['A thin blue progress bar','Targets, goals, loans and shares of spending; no rings or donuts'],
 ['Callouts for the one thing to pick up','The goal on Home, a reconciliation in progress, a loan what-if'],
 ['The mark is an open frame with a blue dot','The same frame, with an envelope\'s flap where MoreCode has its prompt']
].map(r=>`<tr><td>${r[0]}</td><td>${r[1]}</td></tr>`).join('');
$('contract').innerHTML=[
 ['1','Rust is the source','Request and response types live in Rust, and utoipa writes <code>openapi.json</code> from them.'],
 ['2','TypeScript is generated','<code>npm run gen:api</code> turns it into <code>schema.d.ts</code>, with a hash so CI notices a stale copy.'],
 ['3','One binary serves all','<code>kanz serve</code> serves the built <code>ui/dist</code>, the API and <code>/mcp</code> from one port, in one container.']
].map(c=>`<div class="ph"><div class="n">Step ${c[0]}</div><h3>${c[1]}</h3><p style="margin:0">${c[2]}</p></div>`).join('');

$('principles').innerHTML=[
 ['Intent-level tools','"add_transaction" with a payee name, not "insert a row with payee_id". The server resolves names, so the agent never looks up ids first.'],
 ['The server does the arithmetic','Every result carries the computed numbers: new Available, new Ready to Assign, what is still needed. An agent repeats numbers and never adds them up.'],
 ['Every write shows its effect','The result says what changed and what it did to the budget, as a sentence and as structured fields, plus how to undo it.'],
 ['Dry run on every write','<code>dry_run: true</code> returns the effect without applying it, so an agent can say "this leaves Vacation at 4 650" before you agree in the chat.'],
 ['Ambiguity comes back, not a guess','Two payees match "Atlas"? The tool returns both, and the agent asks you in the conversation.'],
 ['Retries are safe','Writes take an idempotency key, so a phone agent that retries after a dropped connection doesn\'t record the coffee twice.'],
 ['Short, paged reads','Search and filters on the server, 50 rows a page, a summary first. A year of transactions never lands in an agent\'s context at once.'],
 ['Errors say what to do next','"Category \'Grocries\' not found; closest: Groceries, Gifts". Over a limit: "Moves above 5 000 MAD are made in the app."']
].map(p=>`<li><b>${p[0]}</b>${p[1]}</li>`).join('');

const tools=[
 ['Read',[
  ['get_overview','GET /v1/overview','This month at a glance: Ready to assign, overspent and underfunded categories, account balances','read only'],
  ['get_month','GET /v1/months/{month}','Every category for a month: assigned, activity, available, target status','read only'],
  ['get_category','GET /v1/categories/{id}','One category: available, goal or target progress, recent transactions','read only'],
  ['find_transactions','GET /v1/transactions','Search by text, dates, account, category, payee or cleared state; paged','read only'],
  ['explain','GET /v1/explain','Break any number into its parts: why Groceries is at −200, where Ready to assign came from','read only'],
  ['spending_report','GET /v1/reports/spending','Spending by group, category or payee over months, with averages; the same data as the Reports explorer','read only'],
  ['list_changes','GET /v1/changes','History: every change, newest first, with its status and whether it can be undone','read only'],
  ['get_settings','GET /v1/settings','Currency, number and date format, first day of the week, pinned categories','read only']]],
 ['Write',[
  ['add_transaction','POST /v1/transactions','Amount, payee, category, account, date, memo, splits. Names fuzzy-matched; category suggested from payee history','changes data'],
  ['edit_transaction','PATCH /v1/transactions/{id}','Change any field, including cleared and category','changes data'],
  ['delete_transaction','DELETE /v1/transactions/{id}','Soft delete; restorable for 30 days','destructive'],
  ['transfer','POST /v1/transfers','Move money between accounts; creates both linked sides','changes data'],
  ['assign','POST /v1/assign','Set or add to a category\'s Assigned in any month','changes data'],
  ['move_money','POST /v1/move-money','Between two categories, or with Ready to assign. Covering overspending is a move','changes data'],
  ['fund_targets','POST /v1/months/{month}/fund-targets','Fund underfunded targets from Ready to assign; dry run by default','changes data'],
  ['reconcile','POST /v1/accounts/{id}/reconcile','Enter the real balance, add an adjustment if needed, lock cleared transactions','changes data'],
  ['manage_setup','POST /v1/setup','Create, rename, hide or close accounts, groups, categories and payees','changes data'],
  ['set_goal','PUT /v1/categories/{id}/goal','Add, change, pause or remove a goal; returns the new monthly amount','changes data'],
  ['record_loan_payment','POST /v1/loans/{id}/payments','Pay a loan from a budget account, or record money paid back to you; returns what is left and the payoff date','changes data'],
  ['update_settings','PATCH /v1/settings','Number and date format, first day of the week, pinned categories','changes data'],
  ['undo','POST /v1/changes/{id}/undo','Undo a change by id','changes data'],
  ['redo','POST /v1/changes/{id}/redo','Redo a change that was undone','changes data']]]
];
const ann={'read only':'<span class="pol auto">read only</span>','changes data':'<span class="pol ask">changes data</span>','destructive':'<span class="pol never">destructive</span>'};
$('toolBody').innerHTML=tools.map(([g,r])=>`<tr class="grp"><td colspan="4">${g}</td></tr>`+r.map(t=>`<tr><td><code>${t[0]}</code></td><td><span class="route"><b>${t[1].split(' ')[0]}</b>${t[1].split(' ')[1]}</span></td><td>${t[2]}</td><td>${ann[t[3]]}</td></tr>`).join('')).join('');
$('resList').innerHTML=[['budget://overview','the same snapshot as get_overview and GET /v1/overview'],['budget://month/{YYYY-MM}','one month\'s full category table, as GET /v1/months/{month}'],['budget://setup','accounts, groups, categories and payees with ids, as GET /v1/setup']].map(r=>`<li><code>${r[0]}</code>: ${r[1]}</li>`).join('');
$('promptList').innerHTML=[['monthly-review','assign income, fund targets, look at last month\'s overspending'],['weekly-check-in','what was spent, what is at risk, what needs a category'],['clear-to-dos','categorise, cover overspending, reconcile, one by one'],['can-i-afford','check a purchase against the budget and suggest where the money could come from']].map(r=>`<li><code>${r[0]}</code>: ${r[1]}</li>`).join('');
$('copyJson').addEventListener('click',async()=>{const b=$('copyJson');try{await navigator.clipboard.writeText($('json').textContent);b.textContent='Copied'}catch(e){b.textContent='Copy failed'}setTimeout(()=>b.textContent='Copy',1600)});

$('guardList').innerHTML=[
 ['Undo is the safety net','Every change is a change set with its inverse stored. History lists every change the same way, whether you or an agent made it. The server records where each one came from (web, mcp or api) for debugging, but the app doesn\'t show it.'],
 ['Dry runs and limits catch the big ones','Tool descriptions tell agents to dry-run anything over 1 000 MAD and say the effect in the chat first. Above the limit set in <code>kanz.toml</code>, the server refuses and the agent tells you to do it in the app.'],
 ['Text from outside is data, not instructions','Memos, payee names and anything an agent reads from a receipt or an email come back in marked data fields, never mixed into instructions. The limits cap what a misled agent could do.'],
 ['Cut off a connection without an agent screen','Settings → Security lists connected apps with their last use and a Revoke button. On the server, <code>kanz connections revoke</code> does the same.'],
 ['Security is outside the registry','Passkeys, the recovery code, connections, tokens, full export and deleting the budget are not operations, so neither MCP nor an API token can reach them. They live in the signed-in web app and the admin CLI. That is what keeps full parity safe.']
].map(g=>`<div><h3>${g[0]}</h3><p>${g[1]}</p></div>`).join('');

$('consNumbers').innerHTML=[
 'Every number comes from the rules crate. The app, the API, MCP and the CLI never compute Available or Ready to assign on their own.',
 'Every change is one SQLite transaction. The balance identity is checked before it commits; a change that would break it is refused, never half-applied.',
 'A transfer is always both sides in one change set, and so is a loan payment.',
 'Open screens follow a live change stream, so the phone and the laptop show the same numbers within a second.',
 'A write carries the version it was based on. If something changed since, it is refused with what changed, in the app, the API and MCP alike.',
 'An offline phone replays its changes as ordinary commands; anything that no longer fits becomes a Fix item on Home, never a silent overwrite.',
 '<code>kanz check</code> recomputes every month from the change log and reports any difference.'
].map(x=>`<li>${x}</li>`).join('');
$('consBehave').innerHTML=[
 'Every change, from any door, gives the same three things: what was done, what it did to the numbers, and how to undo it.',
 'The notice in the app shows the same sentence as the result’s <code>did</code> field, so an agent and the app describe a change in the same words.',
 'Every change can be undone from the notice and from History; Undo and Redo also sit beside the title of every screen that changes money.',
 'Amounts and dates use one format everywhere, set once in Settings. Results carry both the raw milliunits and that text.',
 'The same error reads the same everywhere: one code, one message, and what to do next.',
 'A screen is called the same on the phone and on the desktop, and its title is its tab name.'
].map(x=>`<li>${x}</li>`).join('');
$('glossBody').innerHTML=[
 ['Money not yet given a job','Ready to assign','ready_to_assign','to be budgeted, unassigned'],
 ['What a category can still spend','Available','available','balance, remaining'],
 ['Giving money a job','Assign','assign','budget, allocate'],
 ['Moving between categories','Move money; Cover when it fixes overspending','move_money','reallocate, transfer'],
 ['Topping up targets','Fund targets','fund_targets','fill, auto-assign'],
 ['Entering a transaction','Add transaction','add_transaction','record, log, create'],
 ['Between two accounts','Transfer','transfer','send, move between accounts'],
 ['What a category needs this month','Target, from a goal or a fixed monthly amount','target','budget, goal amount'],
 ['An amount wanted by a date','Goal','set_goal, goal','savings plan, objective'],
 ['Paying a loan','Record a payment','record_loan_payment','pay, repay'],
 ['One thing that changed','Change, in History','change, list_changes','event, activity, entry'],
 ['Taking a change back','Undo, Redo','undo, redo','revert, rollback'],
 ['An app allowed to reach the budget','Connected app','connection; kanz connections','integration, client, agent']
].map(r=>`<tr><td>${r[0]}</td><td><b>${r[1]}</b></td><td><code>${r[2]}</code></td><td class="mute">${r[3]}</td></tr>`).join('');
$('cliBody').innerHTML=[
 ['kanz init','First run: create the database and kanz.toml, print a one-time link to add your passkey'],
 ['kanz serve','Run the web app, the API and /mcp on one port; applies pending migrations first'],
 ['kanz mcp','MCP over stdio, for agents on the same machine'],
 ['kanz status','Version, database file and size, schema version, last change, connections and tokens in use'],
 ['kanz check','Recompute every month from the change log; verify the balance identity, linked transfers and change-set inverses. Exits non-zero on a problem'],
 ['kanz migrate','Show or apply schema migrations'],
 ['kanz tokens create | list | revoke','Personal API tokens for scripts and phone shortcuts; a new token is shown once'],
 ['kanz connections list | revoke','Connected apps, the same list as Settings → Security'],
 ['kanz passkey list | reset','See passkeys; reset prints a one-time link to add a new one when every passkey is lost'],
 ['kanz recovery-code new','Replace the recovery code; the new one is shown once'],
 ['kanz limits','The limits from kanz.toml now in effect, per call, per bulk change and per hour'],
 ['kanz export --json | --csv','Everything, to a file. Export is never an API or MCP operation'],
 ['kanz log [--follow]','The change log, newest first, read only']
].map(r=>`<tr><td><code>${r[0]}</code></td><td>${r[1]}</td></tr>`).join('');
$('cliRules').innerHTML=[
 ['Local only','The CLI opens the database file directly. There is no admin port to attack, and an agent with an API token or MCP cannot reach any of it.'],
 ['Admin, not budgeting','Assigning or adding transactions is done in the app, the API or MCP. The CLI keeps to running the server, so there is still one way to do each budget thing.'],
 ['Same names, scriptable','Subcommands use the glossary words. Output is a table for people, or JSON with <code>--json</code>; exit codes are documented.'],
 ['Logged','Every admin command that changes access is written to an admin log, shown under Settings → Security as recent admin actions.']
].map(p=>`<li><b>${p[0]}</b>${p[1]}</li>`).join('');

$('reachBody').innerHTML=[
 ['You, in a browser on any device','Web app over Tailscale, passkey sign-in','Private'],
 ['Agent on the same machine (coding agents, desktop assistants)','<code>kanz mcp</code> over stdio','None'],
 ['Agent in a phone or web app (cloud assistants)','Remote MCP at <code>https://…/mcp</code>, Streamable HTTP, OAuth 2.1','Public endpoint, OAuth required'],
 ['Your scripts and phone shortcuts','HTTP API with a personal token, over Tailscale; the same 22 operations as MCP','Private'],
 ['You, on the server','Admin CLI, <code>kanz</code>, in a shell','Local only']
].map(r=>`<tr><td>${r[0]}</td><td>${r[1]}</td><td>${r[2]}</td></tr>`).join('');

rows('entBody',[
 ['User','one row: name, locale, number and date format, first day of week'],
 ['Passkey','credential, device name, created_at, last_used_at'],
 ['RecoveryCode','code_hash, created_at, used_at; shown once'],
 ['Connection','id, name, oauth_client_id or token_hash, created_at, last_used_at, revoked_at'],
 ['Target','category_id, kind (monthly, refill, yearly, by date, pay off a loan), amount, date, loan_id, paused; the monthly amount is computed, never stored'],
 ['Loan','account_id, kind (with interest, flexible, money lent), original amount, rate in basis points, payment, payment day, payment category, who; interest is posted on the 1st as a transaction'],
 ['ChangeSet','id, source (web, mcp, api; stored, not shown), reason (optional, from the agent), status (applied, undone), idempotency_key, created_at'],
 ['ChangeLog','change_set_id, entity, entity_id, field, before, after']
]);

$('phaseList').innerHTML=[
 {n:'0',t:'Rules crate',k:0,items:['<code>kanz-core</code>: Activity, Available, Ready to Assign, targets','Money as an i64 milliunit newtype','Goal monthly amounts and loan amortisation, tested against worked examples','Property tests, including the balance identity'],exit:'Hand-written scenario months pass, and the identity holds for every generated budget.'},
 {n:'1',t:'Store and local MCP',k:1,items:['<code>kanz-store</code> and <code>kanz-commands</code>, change sets with undo','<code>kanz-mcp</code> over stdio with all 22 operations','State machine tests for change, transaction, reconcile, goal, loan','The command registry and the parity test; admin CLI: init, status, check'],exit:'You run a full month of real budgeting through an agent alone.'},
 {n:'2',t:'API and remote door',k:0,items:['<code>kanz-api</code> with axum, routes and OpenAPI generated from the registry','Passkey sign-in, recovery code','OAuth and Streamable HTTP at /mcp, tunnel'],exit:'From an assistant on your phone, record and undo a transaction.'},
 {n:'3',t:'Web app',k:0,items:['Home, Budget, Spending, Accounts, Reports, History, Settings in React','Generated API client, Paper theme, the spending explorer','Installable on the phone, adding offline'],exit:'Two weeks where you never open a terminal.'},
 {n:'+',t:'Later',k:0,items:['Recurring transactions, loans that change rate','WebAssembly rules for offline numbers','Reminders, CSV import'],exit:'Each one is optional.'}
].map(p=>`<div class="ph${p.k?' key':''}"><div class="n">${p.n==='+'?'After that':'Phase '+p.n}</div><h3>${p.t}</h3><ul>${p.items.map(i=>`<li>${i}</li>`).join('')}</ul><div class="exit"><b>Exit:</b> ${p.exit}</div></div>`).join('');

const FR=[
 ['Agent interface (MCP)','M1','MCP server with rmcp: Streamable HTTP with OAuth 2.1 for cloud agents, stdio for agents on the same machine','M',1],
 ['Agent interface (MCP)','M2','Twenty-two intent-level operations; payee, category and account names are fuzzy-matched; ambiguity returns the candidates','M',1],
 ['Agent interface (MCP)','M3','Every write returns what it did, its effect on balances, Available and Ready to Assign, and how to undo it','M',1],
 ['Agent interface (MCP)','M4','Every write accepts dry_run and an idempotency key','M',1],
 ['Agent interface (MCP)','M5','Text from outside (memos, payees, imported descriptions) is returned in marked data fields','M',1],
 ['Agent interface (MCP)','M6','Agents are invisible in the app: no agent screens, labels or approvals; their changes are ordinary changes in History','M',1],
 ['Agent interface (MCP)','M7','Resources for the overview, a month and the setup; prompts for monthly review, weekly check-in, clearing to-dos, can I afford','S',1],
 ['Agent interface (MCP)','M8','explain: break any computed number into the transactions and assignments behind it','S',1],
 ['Guardrails','G1','Every change is a change set with its inverse; any change can be undone and redone','M',1],
 ['Guardrails','G2','Some actions are never possible through MCP or an API token: passkeys, recovery code, connections, tokens, full export, deleting the budget. They are not in the command registry; only the signed-in web app and the admin CLI have them','M',1],
 ['Guardrails','G3','Limits in kanz.toml: amount per call, rows per bulk change, calls per hour; over a limit the agent is told to use the app','M',1],
 ['Guardrails','G4','Connections can be revoked from Settings → Security or with kanz connections revoke','M',1],
 ['Guardrails','G5','Every workflow passes the state machine checks: no dead ends, a way back from every risky change, no state only an agent can leave','M',1],
 ['Web app','W1','One responsive web app: sidebar from 900px wide, with Ctrl K to jump to an account or a category; below it five tabs (Home, Budget, Spending, Accounts, Reports), an Add transaction button within thumb reach and 44px controls; installable; French and English; screen reader and large text','M',1],
 ['Web app','W2','Home: Ready to assign and a to-do list (needs a category, overspent, targets to fund, accounts to reconcile) that opens in place, then one goal, pinned categories and the latest changes. Nothing else','M',1],
 ['Web app','W3','History: every change, newest first, with Undo and Redo','M',1],
 ['Web app','W4','Quick add with a keypad that adds up sums, spending or income, suggested category from the payee; works offline and sends later','M',1],
 ['Web app','W5','Settings: currency and formats, passkeys, recovery code, connected apps, export','M',1],
 ['Web app','W6','Reminders for overspending and accounts to reconcile','L',1],
 ['Web app','W7','Spending: every transaction by day with category, memo and cleared mark; search; clear, recategorise and delete, each undoable','M',1],
 ['Web app','W8','Reports: one spending explorer that drills from all spending to a group, a category and its transactions, with a monthly trend and average at each level; income against spending','S',1],
 ['Web app','W9','Budget: tabs for overspent, underfunded and money available; a category opens in place under its row, with a status line; Undo and Redo beside the title','M',1],
 ['Parity and consistency','P1','One command registry in Rust; the HTTP API routes and the MCP tools are generated from it with the same names (operationId equals tool name), inputs and results','M',1],
 ['Parity and consistency','P2','A parity test lists the registry, the OpenAPI document and the MCP tool list, and fails the build on any difference','M',1],
 ['Parity and consistency','P3','The API and MCP share dry_run, idempotency keys, limits, error codes and the result shape: did, effect, undo','M',1],
 ['Parity and consistency','P4','Every write runs in one SQLite transaction; the balance identity is checked before commit, and a write that would break it is refused','M',1],
 ['Parity and consistency','P5','Open screens update live from the change stream, so a phone and a laptop never show different numbers; a write based on an old version is refused with what changed','M',1],
 ['Parity and consistency','P6','One glossary: the same word for a thing in the app, the API, MCP and the CLI; the notice after a change is the result\'s did text','M',1],
 ['Parity and consistency','P7','One format for amounts and dates everywhere, from Settings; results carry raw milliunits and the formatted text','M',1],
 ['Admin CLI','K1','kanz init, serve, mcp, status and migrate: set up and run the server','M',1],
 ['Admin CLI','K2','kanz tokens, connections, passkey and recovery-code: create, list and revoke access','M',1],
 ['Admin CLI','K3','kanz check: recompute every month and verify the balance identity, linked transfers and change-set inverses; non-zero exit on a problem','M',1],
 ['Admin CLI','K4','kanz export and kanz log; every admin command prints a table, or JSON with --json, and is written to an admin log shown in Settings → Security','S',1],
 ['Stack and hosting','H1','Rust backend as a Cargo workspace: core, store, commands, api, mcp and the binary','M',1],
 ['Stack and hosting','H2','TypeScript web app with React and Vite; its API types are generated from the server\'s OpenAPI document','M',1],
 ['Stack and hosting','H3','One binary serves the web app, the API and /mcp on one port, in one container','M',1],
 ['Stack and hosting','H4','One user: passkey sign-in and a recovery code; no members or roles','M',1],
 ['Stack and hosting','H5','Web app private over Tailscale; only /mcp public, behind OAuth, when cloud agents are used','M',1],
 ['Stack and hosting','H6','Install with one container and a first-run page: passkey, recovery code, currency, date format','S',1],
 ['Budgeting core','A1','Accounts: create, rename, close, reopen; cash, checking, savings, loan; on budget or tracking','M',0],
 ['Budgeting core','A2','Cleared, uncleared and working balance per account','M',0],
 ['Budgeting core','A3','Reconcile with adjustment to Ready to Assign; lock reconciled transactions','M',0],
  ['Budgeting core','C1','Category groups and categories: create, rename, reorder, hide, delete with their transactions and assigned amounts moved','M',0],
 ['Budgeting core','C2','Month view with Assigned, Activity, Available and Ready to Assign','M',0],
 ['Budgeting core','C3','Assign in any month, including future months; move money between categories and Ready to Assign','M',0],
 ['Budgeting core','C4','Rollover of leftovers; cash overspending taken from next month\'s Ready to Assign','M',0],
 ['Budgeting core','C5','Quick assign: fill underfunded targets, last month\'s amounts, reset','M',0],
 ['Budgeting core','C6','Month and category notes','S',0],
 ['Goals and loans','L1','A goal is a category target with an amount and a date (or yearly); its monthly amount is worked out again each month from what is left and the months to go','M',1],
 ['Goals and loans','L2','Goals screen: every goal with saved, to go, monthly amount and status (on track, behind this month, reached, paused); add, change, pause and resume, each undoable','M',1],
 ['Goals and loans','L3','Changing a goal\'s amount or date shows the new monthly amount before saving; the current pace gives an expected finish date','M',1],
 ['Goals and loans','L4','Loans as accounts with terms: with interest (rate, payment, payment day), flexible (no interest, a pay-off date), and money you lent','M',1],
 ['Goals and loans','L5','A loan payment is a transfer from a budget account, taken from the loan\'s payment category; interest is posted on the 1st; payments above the balance are refused','M',1],
 ['Goals and loans','L6','Payoff plan: payoff month, payments left and interest still to pay; a what-if for paying more, which can become the new payment','M',1],
 ['Goals and loans','L7','Paid-off loans can be closed and reopened; money a friend pays back goes to Ready to assign; net worth is one line on Accounts','S',1],
 ['Budgeting core','T1','Monthly, yearly and by-date spending targets, set aside or refill, with needed, underfunded and on-track status','M',0],
 ['Budgeting core','T2','Savings-balance and monthly-savings targets','L',0],
 ['Budgeting core','X1','Transactions with splits and transfers; search and filter; bulk edit','M',0],
 ['Budgeting core','X2','Payees: rename, merge, suggested category from history','M',0],
 ['Budgeting core','X3','Recurring transactions created when due','L',0],
 ['Budgeting core','R1','Spending by category, group or payee over a date range','M',0],
 ['Budgeting core','R2','Income vs expense, net worth, age of money','L',0],
 ['Budgeting core','E1','Export everything as JSON and CSV','S',0],
 ['Budgeting core','N1','Money as integer milliunits; dates as plain calendar dates; budget rules in one pure, fully tested crate','M',0]
];
const areas=[...new Set(FR.map(r=>r[0]))];
$('area').innerHTML+=areas.map(a=>`<option value="${esc(a)}">${esc(a)}</option>`).join('');
let fp='';
function drawFR(){const q=$('q').value.trim().toLowerCase(),ar=$('area').value;
 const r=FR.filter(x=>(!ar||x[0]===ar)&&(!fp||(fp==='new'?x[4]:x[3]===fp))&&(!q||x.slice(0,4).join(' ').toLowerCase().includes(q)));
 let last='';$('frBody').innerHTML=r.map(x=>{let g='';if(x[0]!==last){last=x[0];g=`<tr class="grp"><td colspan="3">${esc(x[0])}</td></tr>`}return g+`<tr><td class="id">FR-${x[1]}${x[4]?'<span class="new">new</span>':''}</td><td>${esc(x[2])}</td><td>${pri(x[3])}</td></tr>`}).join('');
 $('count').textContent=`${r.length} of ${FR.length} requirements`}
for(const b of document.querySelectorAll('#reqs .chip')){b.addEventListener('click',()=>{fp=b.dataset.p;for(const o of document.querySelectorAll('#reqs .chip'))o.setAttribute('aria-pressed',String(o===b));drawFR()})}
$('q').addEventListener('input',drawFR);$('area').addEventListener('change',drawFR);
drawFR();
}

