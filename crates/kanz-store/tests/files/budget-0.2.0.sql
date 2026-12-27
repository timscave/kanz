-- A small budget made with the command line of Kanz 0.2.0, and what sqlite3 .dump says of it. The two
-- tokens that stand have readable texts in their place, so that the tests can ask with them:
-- `the assistant of the test` and `the sheet of the test`.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    currency TEXT NOT NULL,
    numbers TEXT NOT NULL,
    dates TEXT NOT NULL,
    week_starts TEXT NOT NULL,
    began TEXT NOT NULL
) STRICT;
INSERT INTO settings VALUES(1,'MAD','1 234.56','15 Dec 2026','monday','2026-12');
CREATE TABLE accounts (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    on_budget INTEGER NOT NULL,
    position INTEGER NOT NULL,
    closed INTEGER NOT NULL,
    added TEXT NOT NULL,
    reconciled TEXT
, matched INTEGER) STRICT;
INSERT INTO accounts VALUES(1,'Current account','current',1,0,0,'2026-12-15',NULL,NULL);
INSERT INTO accounts VALUES(3,'Cash','cash',1,1,0,'2026-12-15',NULL,NULL);
INSERT INTO accounts VALUES(12,'Car loan','loan',0,2,0,'2026-12-15',NULL,NULL);
CREATE TABLE category_groups (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    colour TEXT NOT NULL,
    position INTEGER NOT NULL,
    hidden INTEGER NOT NULL
) STRICT;
INSERT INTO category_groups VALUES(5,'Everyday','#3B5BC0',0,0);
CREATE TABLE categories (
    id INTEGER PRIMARY KEY,
    group_id INTEGER NOT NULL REFERENCES category_groups DEFERRABLE INITIALLY DEFERRED,
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    hidden INTEGER NOT NULL,
    pinned INTEGER,
    note TEXT NOT NULL
) STRICT;
INSERT INTO categories VALUES(6,5,'Groceries',0,0,NULL,'');
INSERT INTO categories VALUES(7,5,'Eating out',1,0,NULL,'');
CREATE TABLE loans (
    account_id INTEGER PRIMARY KEY REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    kind TEXT NOT NULL,
    original INTEGER NOT NULL,
    rate INTEGER NOT NULL,
    payment INTEGER NOT NULL,
    payment_day INTEGER,
    category_id INTEGER REFERENCES categories DEFERRABLE INITIALLY DEFERRED,
    who TEXT NOT NULL,
    interest_through TEXT
) STRICT;
INSERT INTO loans VALUES(12,'interest',6000000,600,500000,5,NULL,'','2026-12');
CREATE TABLE targets (
    category_id INTEGER PRIMARY KEY REFERENCES categories DEFERRABLE INITIALLY DEFERRED,
    kind TEXT NOT NULL,
    amount INTEGER NOT NULL,
    by_month TEXT,
    yearly INTEGER NOT NULL,
    loan_id INTEGER REFERENCES loans DEFERRABLE INITIALLY DEFERRED,
    paused INTEGER NOT NULL,
    since TEXT NOT NULL
) STRICT;
INSERT INTO targets VALUES(7,'by_date',900000,'2027-06',0,NULL,0,'2026-12');
CREATE TABLE assignments (
    category_id INTEGER NOT NULL REFERENCES categories DEFERRABLE INITIALLY DEFERRED,
    month TEXT NOT NULL,
    amount INTEGER NOT NULL,
    PRIMARY KEY (category_id, month)
) STRICT, WITHOUT ROWID;
INSERT INTO assignments VALUES(6,'2026-12',810000);
INSERT INTO assignments VALUES(7,'2026-12',305000);
CREATE TABLE notes (
    month TEXT PRIMARY KEY,
    text TEXT NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE transactions (
    id INTEGER PRIMARY KEY,
    date TEXT NOT NULL,
    account_id INTEGER NOT NULL REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    title TEXT NOT NULL,
    amount INTEGER NOT NULL,
    kind TEXT NOT NULL,
    transfer_id INTEGER REFERENCES transactions DEFERRABLE INITIALLY DEFERRED,
    transfer_account_id INTEGER REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    deleted TEXT
) STRICT;
INSERT INTO transactions VALUES(2,'2026-12-15',1,'',5000000,'opening',NULL,NULL,NULL);
INSERT INTO transactions VALUES(4,'2026-12-15',3,'',300000,'opening',NULL,NULL,NULL);
INSERT INTO transactions VALUES(8,'2026-12-10',1,'Central market',-120000,'normal',NULL,NULL,NULL);
INSERT INTO transactions VALUES(9,'2026-12-15',3,'Bakery',-60000,'normal',NULL,NULL,NULL);
INSERT INTO transactions VALUES(10,'2026-12-15',1,'',-100000,'normal',11,3,NULL);
INSERT INTO transactions VALUES(11,'2026-12-15',3,'',100000,'normal',10,1,NULL);
INSERT INTO transactions VALUES(13,'2026-12-15',12,'',-6000000,'opening',NULL,NULL,NULL);
INSERT INTO transactions VALUES(14,'2026-12-15',3,'Kiosk',-15000,'normal',NULL,NULL,NULL);
CREATE TABLE transaction_lines (
    transaction_id INTEGER NOT NULL REFERENCES transactions DEFERRABLE INITIALLY DEFERRED,
    position INTEGER NOT NULL,
    -- A category, 0 for Ready to assign, NULL when it still needs one.
    category_id INTEGER,
    amount INTEGER NOT NULL,
    memo TEXT NOT NULL,
    -- The transaction's date, or NULL when it is deleted.
    date TEXT,
    PRIMARY KEY (transaction_id, position)
) STRICT, WITHOUT ROWID;
INSERT INTO transaction_lines VALUES(2,0,0,5000000,'','2026-12-15');
INSERT INTO transaction_lines VALUES(4,0,0,300000,'','2026-12-15');
INSERT INTO transaction_lines VALUES(8,0,6,-120000,'','2026-12-10');
INSERT INTO transaction_lines VALUES(9,0,6,-40000,'','2026-12-15');
INSERT INTO transaction_lines VALUES(9,1,7,-20000,'Coffee','2026-12-15');
INSERT INTO transaction_lines VALUES(14,0,7,-15000,'','2026-12-15');
CREATE TABLE category_months (
    category_id INTEGER NOT NULL,
    month TEXT NOT NULL,
    carried INTEGER NOT NULL,
    assigned INTEGER NOT NULL,
    activity INTEGER NOT NULL,
    available INTEGER NOT NULL,
    PRIMARY KEY (category_id, month)
) STRICT, WITHOUT ROWID;
INSERT INTO category_months VALUES(6,'2026-12',0,810000,-160000,650000);
INSERT INTO category_months VALUES(7,'2026-12',0,305000,-35000,270000);
CREATE TABLE months (
    month TEXT PRIMARY KEY,
    income INTEGER NOT NULL,
    assigned INTEGER NOT NULL,
    activity INTEGER NOT NULL,
    overspent INTEGER NOT NULL,
    uncategorised INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
INSERT INTO months VALUES('2026-12',5300000,1115000,-195000,0,0);
CREATE TABLE account_months (
    account_id INTEGER NOT NULL,
    month TEXT NOT NULL,
    money_in INTEGER NOT NULL,
    money_out INTEGER NOT NULL,
    PRIMARY KEY (account_id, month)
) STRICT, WITHOUT ROWID;
INSERT INTO account_months VALUES(1,'2026-12',5000000,-220000);
INSERT INTO account_months VALUES(3,'2026-12',400000,-75000);
INSERT INTO account_months VALUES(12,'2026-12',0,-6000000);
CREATE TABLE balances (
    account_id INTEGER PRIMARY KEY,
    working INTEGER NOT NULL) STRICT;
INSERT INTO balances VALUES(1,4780000);
INSERT INTO balances VALUES(3,325000);
INSERT INTO balances VALUES(12,-6000000);
CREATE TABLE changes (
    id INTEGER PRIMARY KEY,
    -- Seconds since 1970.
    at INTEGER NOT NULL,
    operation TEXT NOT NULL,
    -- What a person can filter History by: transactions, budget or accounts.
    area TEXT NOT NULL,
    -- What it did, in the words of its result.
    did TEXT NOT NULL,
    reason TEXT,
    -- Made by the budget itself, such as interest.
    automatic INTEGER NOT NULL,
    -- Which way it came: app, api, mcp, cli.
    door TEXT NOT NULL,
    connection_id INTEGER,
    -- What it did and why, folded for search.
    search TEXT NOT NULL,
    applied INTEGER NOT NULL,
    -- The version of its latest application.
    version INTEGER NOT NULL
) STRICT;
INSERT INTO changes VALUES(1,1797343442,'start_budget','budget','Started the budget',NULL,0,'cli',NULL,'started the budget',1,1);
INSERT INTO changes VALUES(2,1797343443,'manage_setup','accounts','Added the account Cash, with 300.00',NULL,0,'cli',NULL,'added the account cash, with 300.00',1,2);
INSERT INTO changes VALUES(3,1797343443,'manage_setup','budget','Added the group Everyday',NULL,0,'cli',NULL,'added the group everyday',1,3);
INSERT INTO changes VALUES(4,1797343443,'manage_setup','budget','Added the category Groceries in Everyday',NULL,0,'cli',NULL,'added the category groceries in everyday',1,4);
INSERT INTO changes VALUES(5,1797343443,'manage_setup','budget','Added the category Eating out in Everyday',NULL,0,'cli',NULL,'added the category eating out in everyday',1,5);
INSERT INTO changes VALUES(6,1797343443,'assign','budget','Assigned 800.00 to Groceries',NULL,0,'cli',NULL,'assigned 800.00 to groceries',1,6);
INSERT INTO changes VALUES(7,1797343443,'assign','budget','Assigned 300.00 to Eating out',NULL,0,'cli',NULL,'assigned 300.00 to eating out',1,7);
INSERT INTO changes VALUES(8,1797343443,'add_transaction','transactions','Added −120.00 for Central market in Groceries',NULL,0,'cli',NULL,'added −120.00 for central market in groceries',1,8);
INSERT INTO changes VALUES(9,1797343443,'add_transaction','transactions','Added −60.00 for Bakery, split over Groceries and Eating out',NULL,0,'cli',NULL,'added −60.00 for bakery, split over groceries and eating out',1,9);
INSERT INTO changes VALUES(10,1797343443,'transfer','transactions','Transferred 100.00 from Current account to Cash',NULL,0,'cli',NULL,'transferred 100.00 from current account to cash',1,10);
INSERT INTO changes VALUES(11,1797343443,'manage_setup','accounts','Added the account Car loan, with −6 000.00',NULL,0,'cli',NULL,'added the account car loan, with −6 000.00',1,11);
INSERT INTO changes VALUES(12,1797343444,'set_goal','budget','Added the goal Eating out: 900.00 by Jun 2027',NULL,0,'cli',NULL,'added the goal eating out: 900.00 by jun 2027',1,12);
INSERT INTO changes VALUES(13,1797343444,'assign','budget','Assigned 25.00 to Groceries',NULL,0,'cli',NULL,'assigned 25.00 to groceries',0,14);
INSERT INTO changes VALUES(14,1797343446,'assign','budget','Assigned 10.00 to Groceries',NULL,0,'api',2,'assigned 10.00 to groceries',1,15);
INSERT INTO changes VALUES(15,1797343446,'assign','budget','Assigned 5.00 to Eating out',NULL,0,'api',3,'assigned 5.00 to eating out',1,16);
INSERT INTO changes VALUES(16,1797343446,'add_transaction','transactions','Added −15.00 for Kiosk in Eating out','From a receipt',0,'mcp',1,'added −15.00 for kiosk in eating out from a receipt',1,17);
CREATE TABLE applications (
    version INTEGER PRIMARY KEY,
    change_id INTEGER NOT NULL REFERENCES changes,
    kind TEXT NOT NULL,
    at INTEGER NOT NULL,
    connection_id INTEGER,
    -- The record it made or changed, and what it did to the balances, as JSON.
    record_id INTEGER,
    effect TEXT,
    -- Of a write that may be sent again, and what it asked.
    idempotency_key TEXT,
    request TEXT
) STRICT;
INSERT INTO applications VALUES(1,1,'do',1797343442,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":0,"text":"0.00"},"after":{"milli":5000000,"text":"5 000.00"}},"categories":[],"accounts":[{"id":1,"name":"Current account","before":{"milli":0,"text":"0.00"},"after":{"milli":5000000,"text":"5 000.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(2,2,'do',1797343443,NULL,3,'{"month":"2026-12","ready_to_assign":{"before":{"milli":5000000,"text":"5 000.00"},"after":{"milli":5300000,"text":"5 300.00"}},"categories":[],"accounts":[{"id":3,"name":"Cash","before":{"milli":0,"text":"0.00"},"after":{"milli":300000,"text":"300.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(3,3,'do',1797343443,NULL,5,'{"month":"2026-12","ready_to_assign":{"before":{"milli":5300000,"text":"5 300.00"},"after":{"milli":5300000,"text":"5 300.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(4,4,'do',1797343443,NULL,6,'{"month":"2026-12","ready_to_assign":{"before":{"milli":5300000,"text":"5 300.00"},"after":{"milli":5300000,"text":"5 300.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(5,5,'do',1797343443,NULL,7,'{"month":"2026-12","ready_to_assign":{"before":{"milli":5300000,"text":"5 300.00"},"after":{"milli":5300000,"text":"5 300.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(6,6,'do',1797343443,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":5300000,"text":"5 300.00"},"after":{"milli":4500000,"text":"4 500.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":0,"text":"0.00"},"after":{"milli":800000,"text":"800.00"}}],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(7,7,'do',1797343443,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4500000,"text":"4 500.00"},"after":{"milli":4200000,"text":"4 200.00"}},"categories":[{"id":7,"name":"Eating out","before":{"milli":0,"text":"0.00"},"after":{"milli":300000,"text":"300.00"}}],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(8,8,'do',1797343443,NULL,8,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4200000,"text":"4 200.00"},"after":{"milli":4200000,"text":"4 200.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":800000,"text":"800.00"},"after":{"milli":680000,"text":"680.00"}}],"accounts":[{"id":1,"name":"Current account","before":{"milli":5000000,"text":"5 000.00"},"after":{"milli":4880000,"text":"4 880.00"}}],"notes":[]}','first-market','add_transaction {"account":"Current account","amount":120,"category":"Groceries","date":"2026-12-10","title":"Central market"}');
INSERT INTO applications VALUES(9,9,'do',1797343443,NULL,9,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4200000,"text":"4 200.00"},"after":{"milli":4200000,"text":"4 200.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":680000,"text":"680.00"},"after":{"milli":640000,"text":"640.00"}},{"id":7,"name":"Eating out","before":{"milli":300000,"text":"300.00"},"after":{"milli":280000,"text":"280.00"}}],"accounts":[{"id":3,"name":"Cash","before":{"milli":300000,"text":"300.00"},"after":{"milli":240000,"text":"240.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(10,10,'do',1797343443,NULL,10,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4200000,"text":"4 200.00"},"after":{"milli":4200000,"text":"4 200.00"}},"categories":[],"accounts":[{"id":1,"name":"Current account","before":{"milli":4880000,"text":"4 880.00"},"after":{"milli":4780000,"text":"4 780.00"}},{"id":3,"name":"Cash","before":{"milli":240000,"text":"240.00"},"after":{"milli":340000,"text":"340.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(11,11,'do',1797343443,NULL,12,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4200000,"text":"4 200.00"},"after":{"milli":4200000,"text":"4 200.00"}},"categories":[],"accounts":[{"id":12,"name":"Car loan","before":{"milli":0,"text":"0.00"},"after":{"milli":-6000000,"text":"−6 000.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(12,12,'do',1797343444,NULL,7,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4200000,"text":"4 200.00"},"after":{"milli":4200000,"text":"4 200.00"}},"categories":[],"accounts":[],"notes":["129.00 a month from now to Jun 2027."]}',NULL,NULL);
INSERT INTO applications VALUES(13,13,'do',1797343444,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4200000,"text":"4 200.00"},"after":{"milli":4175000,"text":"4 175.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":640000,"text":"640.00"},"after":{"milli":665000,"text":"665.00"}}],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(14,13,'undo',1797343444,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4175000,"text":"4 175.00"},"after":{"milli":4200000,"text":"4 200.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":665000,"text":"665.00"},"after":{"milli":640000,"text":"640.00"}}],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(15,14,'do',1797343446,2,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4200000,"text":"4 200.00"},"after":{"milli":4190000,"text":"4 190.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":640000,"text":"640.00"},"after":{"milli":650000,"text":"650.00"}}],"accounts":[],"notes":[]}','sheet-1','assign {"add":10,"category":"Groceries"}');
INSERT INTO applications VALUES(16,15,'do',1797343446,3,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4190000,"text":"4 190.00"},"after":{"milli":4185000,"text":"4 185.00"}},"categories":[{"id":7,"name":"Eating out","before":{"milli":280000,"text":"280.00"},"after":{"milli":285000,"text":"285.00"}}],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(17,16,'do',1797343446,1,14,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4185000,"text":"4 185.00"},"after":{"milli":4185000,"text":"4 185.00"}},"categories":[{"id":7,"name":"Eating out","before":{"milli":285000,"text":"285.00"},"after":{"milli":270000,"text":"270.00"}}],"accounts":[{"id":3,"name":"Cash","before":{"milli":340000,"text":"340.00"},"after":{"milli":325000,"text":"325.00"}}],"notes":[]}',NULL,NULL);
CREATE TABLE application_rows (
    version INTEGER NOT NULL REFERENCES applications,
    position INTEGER NOT NULL,
    entity TEXT NOT NULL,
    record_id INTEGER NOT NULL,
    before TEXT,
    after TEXT,
    PRIMARY KEY (version, position)
) STRICT, WITHOUT ROWID;
INSERT INTO application_rows VALUES(1,0,'settings',1,NULL,'{"began":"2026-12","currency":"MAD","dates":"15 Dec 2026","numbers":"1 234.56","week_starts":"monday"}');
INSERT INTO application_rows VALUES(1,1,'account',1,NULL,'{"added":"2026-12-15","closed":false,"id":1,"kind":"current","matched":null,"name":"Current account","on_budget":true,"position":0,"reconciled":null}');
INSERT INTO application_rows VALUES(1,2,'transaction',2,NULL,'{"account":1,"amount":5000000,"date":"2026-12-15","deleted":null,"id":2,"kind":"opening","lines":[{"amount":5000000,"category":0}],"title":"","transfer":null}');
INSERT INTO application_rows VALUES(2,0,'account',3,NULL,'{"added":"2026-12-15","closed":false,"id":3,"kind":"cash","matched":null,"name":"Cash","on_budget":true,"position":1,"reconciled":null}');
INSERT INTO application_rows VALUES(2,1,'transaction',4,NULL,'{"account":3,"amount":300000,"date":"2026-12-15","deleted":null,"id":4,"kind":"opening","lines":[{"amount":300000,"category":0}],"title":"","transfer":null}');
INSERT INTO application_rows VALUES(3,0,'group',5,NULL,'{"colour":"#3B5BC0","hidden":false,"id":5,"name":"Everyday","position":0}');
INSERT INTO application_rows VALUES(4,0,'category',6,NULL,'{"group":5,"hidden":false,"id":6,"name":"Groceries","note":"","pinned":null,"position":0}');
INSERT INTO application_rows VALUES(5,0,'category',7,NULL,'{"group":5,"hidden":false,"id":7,"name":"Eating out","note":"","pinned":null,"position":1}');
INSERT INTO application_rows VALUES(6,0,'assignment',624323,NULL,'{"amount":800000,"category":6,"month":"2026-12"}');
INSERT INTO application_rows VALUES(7,0,'assignment',724323,NULL,'{"amount":300000,"category":7,"month":"2026-12"}');
INSERT INTO application_rows VALUES(8,0,'transaction',8,NULL,'{"account":1,"amount":-120000,"date":"2026-12-10","deleted":null,"id":8,"kind":"normal","lines":[{"amount":-120000,"category":6}],"title":"Central market","transfer":null}');
INSERT INTO application_rows VALUES(9,0,'transaction',9,NULL,'{"account":3,"amount":-60000,"date":"2026-12-15","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-40000,"category":6},{"amount":-20000,"category":7,"memo":"Coffee"}],"title":"Bakery","transfer":null}');
INSERT INTO application_rows VALUES(10,0,'transaction',10,NULL,'{"account":1,"amount":-100000,"date":"2026-12-15","deleted":null,"id":10,"kind":"normal","lines":[],"title":"","transfer":{"account":3,"transaction":11}}');
INSERT INTO application_rows VALUES(10,1,'transaction',11,NULL,'{"account":3,"amount":100000,"date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[],"title":"","transfer":{"account":1,"transaction":10}}');
INSERT INTO application_rows VALUES(11,0,'account',12,NULL,'{"added":"2026-12-15","closed":false,"id":12,"kind":"loan","matched":null,"name":"Car loan","on_budget":false,"position":2,"reconciled":null}');
INSERT INTO application_rows VALUES(11,1,'loan',12,NULL,'{"account":12,"category":null,"interest_through":"2026-12","kind":"interest","original":6000000,"payment":500000,"payment_day":5,"rate":600,"who":""}');
INSERT INTO application_rows VALUES(11,2,'transaction',13,NULL,'{"account":12,"amount":-6000000,"date":"2026-12-15","deleted":null,"id":13,"kind":"opening","lines":[],"title":"","transfer":null}');
INSERT INTO application_rows VALUES(12,0,'target',7,NULL,'{"amount":900000,"by":"2027-06","category":7,"kind":"by_date","loan":null,"paused":false,"since":"2026-12","yearly":false}');
INSERT INTO application_rows VALUES(13,0,'assignment',624323,'{"amount":800000,"category":6,"month":"2026-12"}','{"amount":825000,"category":6,"month":"2026-12"}');
INSERT INTO application_rows VALUES(14,0,'assignment',624323,'{"amount":825000,"category":6,"month":"2026-12"}','{"amount":800000,"category":6,"month":"2026-12"}');
INSERT INTO application_rows VALUES(15,0,'assignment',624323,'{"amount":800000,"category":6,"month":"2026-12"}','{"amount":810000,"category":6,"month":"2026-12"}');
INSERT INTO application_rows VALUES(16,0,'assignment',724323,'{"amount":300000,"category":7,"month":"2026-12"}','{"amount":305000,"category":7,"month":"2026-12"}');
INSERT INTO application_rows VALUES(17,0,'transaction',14,NULL,'{"account":3,"amount":-15000,"date":"2026-12-15","deleted":null,"id":14,"kind":"normal","lines":[{"amount":-15000,"category":7}],"title":"Kiosk","transfer":null}');
CREATE TABLE connections (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    token_hash TEXT UNIQUE,
    created INTEGER NOT NULL,
    last_used INTEGER,
    revoked INTEGER
) STRICT;
INSERT INTO connections VALUES(1,'Assistant on this computer','mcp','hash of the assistant',1797343444,1797343446,NULL);
INSERT INTO connections VALUES(2,'Budget sheet','token','hash of the sheet',1797343444,1797343446,NULL);
INSERT INTO connections VALUES(3,'Old script','token',NULL,1797343444,1797343446,1797343446);
CREATE TABLE admin_log (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    did TEXT NOT NULL
) STRICT;
INSERT INTO admin_log VALUES(1,1797343444,'Connected Assistant on this computer');
INSERT INTO admin_log VALUES(2,1797343444,'Connected Budget sheet');
INSERT INTO admin_log VALUES(3,1797343444,'Connected Old script');
INSERT INTO admin_log VALUES(4,1797343444,'Checked the books: everything adds up');
INSERT INTO admin_log VALUES(5,1797343446,'Checked the books: everything adds up');
INSERT INTO admin_log VALUES(6,1797343446,'Revoked Old script');
INSERT INTO admin_log VALUES(7,1797343446,'Checked the books: everything adds up');
CREATE INDEX transactions_by_date ON transactions (date, id) WHERE deleted IS NULL;
CREATE INDEX transactions_by_account ON transactions (account_id, date, id) WHERE deleted IS NULL;
CREATE INDEX transactions_deleted ON transactions (deleted, id) WHERE deleted IS NOT NULL;
CREATE INDEX transactions_by_transfer ON transactions (transfer_id) WHERE transfer_id IS NOT NULL;
CREATE INDEX transactions_by_transfer_account ON transactions (transfer_account_id)
    WHERE transfer_account_id IS NOT NULL;
CREATE INDEX lines_by_category ON transaction_lines (category_id, date, transaction_id);
CREATE INDEX changes_by_area ON changes (area, id);
CREATE INDEX changes_undone ON changes (version) WHERE applied = 0;
CREATE INDEX applications_by_change ON applications (change_id, version);
CREATE INDEX applications_by_connection ON applications (connection_id, at)
    WHERE connection_id IS NOT NULL;
CREATE UNIQUE INDEX applications_by_key ON applications (idempotency_key)
    WHERE idempotency_key IS NOT NULL;
CREATE INDEX application_rows_by_record ON application_rows (entity, record_id, version);
COMMIT;
PRAGMA user_version = 3;
