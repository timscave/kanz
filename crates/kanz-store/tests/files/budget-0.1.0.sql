-- A small budget made with the command line of Kanz 0.1.0, and what sqlite3 .dump says of it.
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
) STRICT;
INSERT INTO accounts VALUES(1,'Current account','current',1,0,0,'2026-12-15','2026-12-15');
INSERT INTO accounts VALUES(3,'Cash','cash',1,1,0,'2026-12-15','2026-12-15');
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
CREATE TABLE payees (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    hidden INTEGER NOT NULL
) STRICT;
INSERT INTO payees VALUES(8,'Central market',0);
INSERT INTO payees VALUES(10,'Bakery',0);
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
CREATE TABLE assignments (
    category_id INTEGER NOT NULL REFERENCES categories DEFERRABLE INITIALLY DEFERRED,
    month TEXT NOT NULL,
    amount INTEGER NOT NULL,
    PRIMARY KEY (category_id, month)
) STRICT, WITHOUT ROWID;
INSERT INTO assignments VALUES(6,'2026-12',800000);
INSERT INTO assignments VALUES(7,'2026-12',300000);
CREATE TABLE notes (
    month TEXT PRIMARY KEY,
    text TEXT NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE transactions (
    id INTEGER PRIMARY KEY,
    date TEXT NOT NULL,
    account_id INTEGER NOT NULL REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    payee_id INTEGER REFERENCES payees DEFERRABLE INITIALLY DEFERRED,
    memo TEXT NOT NULL,
    amount INTEGER NOT NULL,
    cleared TEXT NOT NULL,
    kind TEXT NOT NULL,
    transfer_id INTEGER REFERENCES transactions DEFERRABLE INITIALLY DEFERRED,
    transfer_account_id INTEGER REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    deleted TEXT
) STRICT;
INSERT INTO transactions VALUES(2,'2026-12-15',1,NULL,'',5000000,'reconciled','opening',NULL,NULL,NULL);
INSERT INTO transactions VALUES(4,'2026-12-15',3,NULL,'',200000,'reconciled','opening',NULL,NULL,NULL);
INSERT INTO transactions VALUES(9,'2026-12-10',1,8,unistr('Fruit\u000afor the week'),-120000,'reconciled','normal',NULL,NULL,NULL);
INSERT INTO transactions VALUES(11,'2026-12-15',1,10,'Bread',-65000,'reconciled','normal',NULL,NULL,NULL);
INSERT INTO transactions VALUES(12,'2026-12-15',1,8,'',-75000,'reconciled','normal',NULL,NULL,NULL);
INSERT INTO transactions VALUES(13,'2026-12-15',1,NULL,'',-100000,'reconciled','normal',14,3,NULL);
INSERT INTO transactions VALUES(14,'2026-12-15',3,NULL,'',100000,'reconciled','normal',13,1,NULL);
INSERT INTO transactions VALUES(16,'2026-12-15',3,10,'Bakery',-10000,'uncleared','normal',NULL,NULL,NULL);
INSERT INTO transactions VALUES(17,'2026-12-15',3,NULL,'',-10000,'reconciled','adjustment',NULL,NULL,NULL);
INSERT INTO transactions VALUES(18,'2026-12-15',1,8,'',-30000,'uncleared','normal',NULL,NULL,NULL);
INSERT INTO transactions VALUES(19,'2026-12-15',1,NULL,'For the bakery',-20000,'uncleared','normal',20,3,NULL);
INSERT INTO transactions VALUES(20,'2026-12-15',3,NULL,'For the bakery',20000,'uncleared','normal',19,1,NULL);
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
INSERT INTO transaction_lines VALUES(4,0,0,200000,'','2026-12-15');
INSERT INTO transaction_lines VALUES(9,0,6,-120000,'','2026-12-10');
INSERT INTO transaction_lines VALUES(11,0,7,-65000,'','2026-12-15');
INSERT INTO transaction_lines VALUES(12,0,6,-50000,'','2026-12-15');
INSERT INTO transaction_lines VALUES(12,1,7,-25000,'','2026-12-15');
INSERT INTO transaction_lines VALUES(16,0,NULL,-10000,'','2026-12-15');
INSERT INTO transaction_lines VALUES(17,0,0,-10000,'','2026-12-15');
INSERT INTO transaction_lines VALUES(18,0,6,-30000,'','2026-12-15');
CREATE TABLE category_months (
    category_id INTEGER NOT NULL,
    month TEXT NOT NULL,
    carried INTEGER NOT NULL,
    assigned INTEGER NOT NULL,
    activity INTEGER NOT NULL,
    available INTEGER NOT NULL,
    PRIMARY KEY (category_id, month)
) STRICT, WITHOUT ROWID;
INSERT INTO category_months VALUES(6,'2026-12',0,800000,-200000,600000);
INSERT INTO category_months VALUES(7,'2026-12',0,300000,-90000,210000);
CREATE TABLE months (
    month TEXT PRIMARY KEY,
    income INTEGER NOT NULL,
    assigned INTEGER NOT NULL,
    activity INTEGER NOT NULL,
    overspent INTEGER NOT NULL,
    uncategorised INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
INSERT INTO months VALUES('2026-12',5190000,1100000,-290000,0,-10000);
CREATE TABLE account_months (
    account_id INTEGER NOT NULL,
    month TEXT NOT NULL,
    money_in INTEGER NOT NULL,
    money_out INTEGER NOT NULL,
    PRIMARY KEY (account_id, month)
) STRICT, WITHOUT ROWID;
INSERT INTO account_months VALUES(1,'2026-12',5000000,-410000);
INSERT INTO account_months VALUES(3,'2026-12',320000,-20000);
CREATE TABLE balances (
    account_id INTEGER PRIMARY KEY,
    working INTEGER NOT NULL,
    cleared INTEGER NOT NULL,
    uncleared INTEGER NOT NULL,
    to_reconcile INTEGER NOT NULL
) STRICT;
INSERT INTO balances VALUES(1,4590000,4640000,2,0);
INSERT INTO balances VALUES(3,300000,290000,2,0);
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
INSERT INTO changes VALUES(1,1797375915,'start_budget','budget','Started the budget',NULL,0,'cli',NULL,'started the budget',1,1);
INSERT INTO changes VALUES(2,1797375915,'manage_setup','accounts','Added the account Cash, with 200.00',NULL,0,'cli',NULL,'added the account cash, with 200.00',1,2);
INSERT INTO changes VALUES(3,1797375915,'manage_setup','budget','Added the group Everyday',NULL,0,'cli',NULL,'added the group everyday',1,3);
INSERT INTO changes VALUES(4,1797375915,'manage_setup','budget','Added the category Groceries in Everyday',NULL,0,'cli',NULL,'added the category groceries in everyday',1,4);
INSERT INTO changes VALUES(5,1797375915,'manage_setup','budget','Added the category Eating out in Everyday',NULL,0,'cli',NULL,'added the category eating out in everyday',1,5);
INSERT INTO changes VALUES(6,1797375915,'assign','budget','Assigned 800.00 to Groceries',NULL,0,'cli',NULL,'assigned 800.00 to groceries',1,6);
INSERT INTO changes VALUES(7,1797375915,'assign','budget','Assigned 300.00 to Eating out',NULL,0,'cli',NULL,'assigned 300.00 to eating out',1,7);
INSERT INTO changes VALUES(8,1797375915,'add_transaction','transactions','Added −120.00 at Market in Groceries',NULL,0,'cli',NULL,'added −120.00 at market in groceries',1,8);
INSERT INTO changes VALUES(9,1797375915,'add_transaction','transactions','Added −60.00 at Bakery in Eating out',NULL,0,'cli',NULL,'added −60.00 at bakery in eating out',1,9);
INSERT INTO changes VALUES(10,1797375915,'add_transaction','transactions','Added −75.00 at Market, split over Groceries and Eating out',NULL,0,'cli',NULL,'added −75.00 at market, split over groceries and eating out',1,10);
INSERT INTO changes VALUES(11,1797375915,'transfer','transactions','Transferred 100.00 from Current account to Cash',NULL,0,'cli',NULL,'transferred 100.00 from current account to cash',1,11);
INSERT INTO changes VALUES(12,1797375981,'mark_cleared','transactions','Marked 3 transactions cleared in Current account and Cash',NULL,0,'cli',NULL,'marked 3 transactions cleared in current account and cash',1,12);
INSERT INTO changes VALUES(13,1797375981,'edit_transaction','transactions','Changed −65.00 at Bakery in Eating out, it was −60.00',NULL,0,'cli',NULL,'changed −65.00 at bakery in eating out, it was −60.00',1,13);
INSERT INTO changes VALUES(14,1797375981,'mark_cleared','transactions','Marked the transfer of 100.00 from Current account to Cash cleared',NULL,0,'cli',NULL,'marked the transfer of 100.00 from current account to cash cleared',1,14);
INSERT INTO changes VALUES(15,1797375981,'delete_transaction','transactions','Deleted −120.00 at Market in Groceries',NULL,0,'cli',NULL,'deleted −120.00 at market in groceries',0,16);
INSERT INTO changes VALUES(16,1797375981,'mark_cleared','transactions','Marked −65.00 at Bakery in Eating out not cleared',NULL,0,'cli',NULL,'marked −65.00 at bakery in eating out not cleared',0,18);
INSERT INTO changes VALUES(17,1797375981,'add_transaction','transactions','Added −10.00 at Kiosk, with no category yet',NULL,0,'cli',NULL,'added −10.00 at kiosk, with no category yet',1,19);
INSERT INTO changes VALUES(18,1797375989,'reconcile','accounts','Reconciled Current account at 4 640.00',NULL,0,'cli',NULL,'reconciled current account at 4 640.00',1,20);
INSERT INTO changes VALUES(19,1797375989,'reconcile','accounts','Reconciled Cash at 290.00',NULL,0,'cli',NULL,'reconciled cash at 290.00',1,21);
INSERT INTO changes VALUES(20,1797375989,'edit_transaction','transactions','Changed −130.00 at Market in Groceries, it was −120.00',NULL,0,'cli',NULL,'changed −130.00 at market in groceries, it was −120.00',0,23);
INSERT INTO changes VALUES(21,1797375989,'add_transaction','transactions','Added −30.00 at Market in Groceries',NULL,0,'cli',NULL,'added −30.00 at market in groceries',1,24);
INSERT INTO changes VALUES(22,1797377107,'edit_transaction','transactions','Changed −120.00 at Market in Groceries',NULL,0,'cli',NULL,'changed −120.00 at market in groceries',1,25);
INSERT INTO changes VALUES(23,1797377107,'manage_setup','budget','Renamed Market to Central market',NULL,0,'cli',NULL,'renamed market to central market',1,26);
INSERT INTO changes VALUES(24,1797377107,'manage_setup','budget','Merged Kiosk into Bakery',NULL,0,'cli',NULL,'merged kiosk into bakery',1,27);
INSERT INTO changes VALUES(25,1797377107,'transfer','transactions','Transferred 20.00 from Current account to Cash',NULL,0,'cli',NULL,'transferred 20.00 from current account to cash',1,28);
INSERT INTO changes VALUES(26,1797377107,'edit_transaction','transactions','Changed −65.00 at Bakery in Eating out',NULL,0,'cli',NULL,'changed −65.00 at bakery in eating out',1,29);
INSERT INTO changes VALUES(27,1797377107,'edit_transaction','transactions','Changed −10.00 at Bakery, with no category yet',NULL,0,'cli',NULL,'changed −10.00 at bakery, with no category yet',1,30);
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
INSERT INTO applications VALUES(1,1,'do',1797375915,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":0,"text":"0.00"},"after":{"milli":5000000,"text":"5 000.00"}},"categories":[],"accounts":[{"id":1,"name":"Current account","before":{"milli":0,"text":"0.00"},"after":{"milli":5000000,"text":"5 000.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(2,2,'do',1797375915,NULL,3,'{"month":"2026-12","ready_to_assign":{"before":{"milli":5000000,"text":"5 000.00"},"after":{"milli":5200000,"text":"5 200.00"}},"categories":[],"accounts":[{"id":3,"name":"Cash","before":{"milli":0,"text":"0.00"},"after":{"milli":200000,"text":"200.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(3,3,'do',1797375915,NULL,5,'{"month":"2026-12","ready_to_assign":{"before":{"milli":5200000,"text":"5 200.00"},"after":{"milli":5200000,"text":"5 200.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(4,4,'do',1797375915,NULL,6,'{"month":"2026-12","ready_to_assign":{"before":{"milli":5200000,"text":"5 200.00"},"after":{"milli":5200000,"text":"5 200.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(5,5,'do',1797375915,NULL,7,'{"month":"2026-12","ready_to_assign":{"before":{"milli":5200000,"text":"5 200.00"},"after":{"milli":5200000,"text":"5 200.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(6,6,'do',1797375915,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":5200000,"text":"5 200.00"},"after":{"milli":4400000,"text":"4 400.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":0,"text":"0.00"},"after":{"milli":800000,"text":"800.00"}}],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(7,7,'do',1797375915,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4400000,"text":"4 400.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[{"id":7,"name":"Eating out","before":{"milli":0,"text":"0.00"},"after":{"milli":300000,"text":"300.00"}}],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(8,8,'do',1797375915,NULL,9,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":800000,"text":"800.00"},"after":{"milli":680000,"text":"680.00"}}],"accounts":[{"id":1,"name":"Current account","before":{"milli":5000000,"text":"5 000.00"},"after":{"milli":4880000,"text":"4 880.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(9,9,'do',1797375915,NULL,11,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[{"id":7,"name":"Eating out","before":{"milli":300000,"text":"300.00"},"after":{"milli":240000,"text":"240.00"}}],"accounts":[{"id":1,"name":"Current account","before":{"milli":4880000,"text":"4 880.00"},"after":{"milli":4820000,"text":"4 820.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(10,10,'do',1797375915,NULL,12,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":680000,"text":"680.00"},"after":{"milli":630000,"text":"630.00"}},{"id":7,"name":"Eating out","before":{"milli":240000,"text":"240.00"},"after":{"milli":215000,"text":"215.00"}}],"accounts":[{"id":1,"name":"Current account","before":{"milli":4820000,"text":"4 820.00"},"after":{"milli":4745000,"text":"4 745.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(11,11,'do',1797375915,NULL,13,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[],"accounts":[{"id":1,"name":"Current account","before":{"milli":4745000,"text":"4 745.00"},"after":{"milli":4645000,"text":"4 645.00"}},{"id":3,"name":"Cash","before":{"milli":200000,"text":"200.00"},"after":{"milli":300000,"text":"300.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(12,12,'do',1797375981,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(13,13,'do',1797375981,NULL,11,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[{"id":7,"name":"Eating out","before":{"milli":215000,"text":"215.00"},"after":{"milli":210000,"text":"210.00"}}],"accounts":[{"id":1,"name":"Current account","before":{"milli":4645000,"text":"4 645.00"},"after":{"milli":4640000,"text":"4 640.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(14,14,'do',1797375981,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(15,15,'do',1797375981,NULL,9,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":630000,"text":"630.00"},"after":{"milli":750000,"text":"750.00"}}],"accounts":[{"id":1,"name":"Current account","before":{"milli":4640000,"text":"4 640.00"},"after":{"milli":4760000,"text":"4 760.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(16,15,'undo',1797375981,NULL,9,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":750000,"text":"750.00"},"after":{"milli":630000,"text":"630.00"}}],"accounts":[{"id":1,"name":"Current account","before":{"milli":4760000,"text":"4 760.00"},"after":{"milli":4640000,"text":"4 640.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(17,16,'do',1797375981,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(18,16,'undo',1797375981,NULL,NULL,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(19,17,'do',1797375981,NULL,16,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[],"accounts":[{"id":3,"name":"Cash","before":{"milli":300000,"text":"300.00"},"after":{"milli":290000,"text":"290.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(20,18,'do',1797375989,NULL,1,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4100000,"text":"4 100.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(21,19,'do',1797375989,NULL,3,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4100000,"text":"4 100.00"},"after":{"milli":4090000,"text":"4 090.00"}},"categories":[],"accounts":[{"id":3,"name":"Cash","before":{"milli":290000,"text":"290.00"},"after":{"milli":280000,"text":"280.00"}}],"notes":["An adjustment of −10.00 was added."]}',NULL,NULL);
INSERT INTO applications VALUES(22,20,'do',1797375989,NULL,9,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4090000,"text":"4 090.00"},"after":{"milli":4090000,"text":"4 090.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":630000,"text":"630.00"},"after":{"milli":620000,"text":"620.00"}}],"accounts":[{"id":1,"name":"Current account","before":{"milli":4640000,"text":"4 640.00"},"after":{"milli":4630000,"text":"4 630.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(23,20,'undo',1797375989,NULL,9,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4090000,"text":"4 090.00"},"after":{"milli":4090000,"text":"4 090.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":620000,"text":"620.00"},"after":{"milli":630000,"text":"630.00"}}],"accounts":[{"id":1,"name":"Current account","before":{"milli":4630000,"text":"4 630.00"},"after":{"milli":4640000,"text":"4 640.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(24,21,'do',1797375989,NULL,18,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4090000,"text":"4 090.00"},"after":{"milli":4090000,"text":"4 090.00"}},"categories":[{"id":6,"name":"Groceries","before":{"milli":630000,"text":"630.00"},"after":{"milli":600000,"text":"600.00"}}],"accounts":[{"id":1,"name":"Current account","before":{"milli":4640000,"text":"4 640.00"},"after":{"milli":4610000,"text":"4 610.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(25,22,'do',1797377107,NULL,9,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4090000,"text":"4 090.00"},"after":{"milli":4090000,"text":"4 090.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(26,23,'do',1797377107,NULL,8,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4090000,"text":"4 090.00"},"after":{"milli":4090000,"text":"4 090.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(27,24,'do',1797377107,NULL,15,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4090000,"text":"4 090.00"},"after":{"milli":4090000,"text":"4 090.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(28,25,'do',1797377107,NULL,19,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4090000,"text":"4 090.00"},"after":{"milli":4090000,"text":"4 090.00"}},"categories":[],"accounts":[{"id":1,"name":"Current account","before":{"milli":4610000,"text":"4 610.00"},"after":{"milli":4590000,"text":"4 590.00"}},{"id":3,"name":"Cash","before":{"milli":280000,"text":"280.00"},"after":{"milli":300000,"text":"300.00"}}],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(29,26,'do',1797377107,NULL,11,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4090000,"text":"4 090.00"},"after":{"milli":4090000,"text":"4 090.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
INSERT INTO applications VALUES(30,27,'do',1797377107,NULL,16,'{"month":"2026-12","ready_to_assign":{"before":{"milli":4090000,"text":"4 090.00"},"after":{"milli":4090000,"text":"4 090.00"}},"categories":[],"accounts":[],"notes":[]}',NULL,NULL);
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
INSERT INTO application_rows VALUES(1,1,'account',1,NULL,'{"added":"2026-12-15","closed":false,"id":1,"kind":"current","name":"Current account","on_budget":true,"position":0,"reconciled":null}');
INSERT INTO application_rows VALUES(1,2,'transaction',2,NULL,'{"account":1,"amount":5000000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":2,"kind":"opening","lines":[{"amount":5000000,"category":0}],"memo":"","payee":null,"transfer":null}');
INSERT INTO application_rows VALUES(2,0,'account',3,NULL,'{"added":"2026-12-15","closed":false,"id":3,"kind":"cash","name":"Cash","on_budget":true,"position":1,"reconciled":null}');
INSERT INTO application_rows VALUES(2,1,'transaction',4,NULL,'{"account":3,"amount":200000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":4,"kind":"opening","lines":[{"amount":200000,"category":0}],"memo":"","payee":null,"transfer":null}');
INSERT INTO application_rows VALUES(3,0,'group',5,NULL,'{"colour":"#3B5BC0","hidden":false,"id":5,"name":"Everyday","position":0}');
INSERT INTO application_rows VALUES(4,0,'category',6,NULL,'{"group":5,"hidden":false,"id":6,"name":"Groceries","note":"","pinned":null,"position":0}');
INSERT INTO application_rows VALUES(5,0,'category',7,NULL,'{"group":5,"hidden":false,"id":7,"name":"Eating out","note":"","pinned":null,"position":1}');
INSERT INTO application_rows VALUES(6,0,'assignment',624323,NULL,'{"amount":800000,"category":6,"month":"2026-12"}');
INSERT INTO application_rows VALUES(7,0,'assignment',724323,NULL,'{"amount":300000,"category":7,"month":"2026-12"}');
INSERT INTO application_rows VALUES(8,0,'payee',8,NULL,'{"hidden":false,"id":8,"name":"Market"}');
INSERT INTO application_rows VALUES(8,1,'transaction',9,NULL,'{"account":1,"amount":-120000,"cleared":"uncleared","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(9,0,'payee',10,NULL,'{"hidden":false,"id":10,"name":"Bakery"}');
INSERT INTO application_rows VALUES(9,1,'transaction',11,NULL,'{"account":1,"amount":-60000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-60000,"category":7}],"memo":"","payee":10,"transfer":null}');
INSERT INTO application_rows VALUES(10,0,'transaction',12,NULL,'{"account":1,"amount":-75000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":12,"kind":"normal","lines":[{"amount":-50000,"category":6},{"amount":-25000,"category":7}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(11,0,'transaction',13,NULL,'{"account":1,"amount":-100000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":13,"kind":"normal","lines":[],"memo":"","payee":null,"transfer":{"account":3,"transaction":14}}');
INSERT INTO application_rows VALUES(11,1,'transaction',14,NULL,'{"account":3,"amount":100000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":14,"kind":"normal","lines":[],"memo":"","payee":null,"transfer":{"account":1,"transaction":13}}');
INSERT INTO application_rows VALUES(12,0,'transaction',9,'{"account":1,"amount":-120000,"cleared":"uncleared","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}','{"account":1,"amount":-120000,"cleared":"cleared","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(12,1,'transaction',12,'{"account":1,"amount":-75000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":12,"kind":"normal","lines":[{"amount":-50000,"category":6},{"amount":-25000,"category":7}],"memo":"","payee":8,"transfer":null}','{"account":1,"amount":-75000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":12,"kind":"normal","lines":[{"amount":-50000,"category":6},{"amount":-25000,"category":7}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(12,2,'transaction',14,'{"account":3,"amount":100000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":14,"kind":"normal","lines":[],"memo":"","payee":null,"transfer":{"account":1,"transaction":13}}','{"account":3,"amount":100000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":14,"kind":"normal","lines":[],"memo":"","payee":null,"transfer":{"account":1,"transaction":13}}');
INSERT INTO application_rows VALUES(13,0,'transaction',11,'{"account":1,"amount":-60000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-60000,"category":7}],"memo":"","payee":10,"transfer":null}','{"account":1,"amount":-65000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-65000,"category":7}],"memo":"","payee":10,"transfer":null}');
INSERT INTO application_rows VALUES(14,0,'transaction',13,'{"account":1,"amount":-100000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":13,"kind":"normal","lines":[],"memo":"","payee":null,"transfer":{"account":3,"transaction":14}}','{"account":1,"amount":-100000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":13,"kind":"normal","lines":[],"memo":"","payee":null,"transfer":{"account":3,"transaction":14}}');
INSERT INTO application_rows VALUES(15,0,'transaction',9,'{"account":1,"amount":-120000,"cleared":"cleared","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}','{"account":1,"amount":-120000,"cleared":"cleared","date":"2026-12-10","deleted":"2026-12-15","id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(16,0,'transaction',9,'{"account":1,"amount":-120000,"cleared":"cleared","date":"2026-12-10","deleted":"2026-12-15","id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}','{"account":1,"amount":-120000,"cleared":"cleared","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(17,0,'transaction',11,'{"account":1,"amount":-65000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-65000,"category":7}],"memo":"","payee":10,"transfer":null}','{"account":1,"amount":-65000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-65000,"category":7}],"memo":"","payee":10,"transfer":null}');
INSERT INTO application_rows VALUES(18,0,'transaction',11,'{"account":1,"amount":-65000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-65000,"category":7}],"memo":"","payee":10,"transfer":null}','{"account":1,"amount":-65000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-65000,"category":7}],"memo":"","payee":10,"transfer":null}');
INSERT INTO application_rows VALUES(19,0,'payee',15,NULL,'{"hidden":false,"id":15,"name":"Kiosk"}');
INSERT INTO application_rows VALUES(19,1,'transaction',16,NULL,'{"account":3,"amount":-10000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":16,"kind":"normal","lines":[{"amount":-10000,"category":null}],"memo":"","payee":15,"transfer":null}');
INSERT INTO application_rows VALUES(20,0,'transaction',13,'{"account":1,"amount":-100000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":13,"kind":"normal","lines":[],"memo":"","payee":null,"transfer":{"account":3,"transaction":14}}','{"account":1,"amount":-100000,"cleared":"reconciled","date":"2026-12-15","deleted":null,"id":13,"kind":"normal","lines":[],"memo":"","payee":null,"transfer":{"account":3,"transaction":14}}');
INSERT INTO application_rows VALUES(20,1,'transaction',12,'{"account":1,"amount":-75000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":12,"kind":"normal","lines":[{"amount":-50000,"category":6},{"amount":-25000,"category":7}],"memo":"","payee":8,"transfer":null}','{"account":1,"amount":-75000,"cleared":"reconciled","date":"2026-12-15","deleted":null,"id":12,"kind":"normal","lines":[{"amount":-50000,"category":6},{"amount":-25000,"category":7}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(20,2,'transaction',11,'{"account":1,"amount":-65000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-65000,"category":7}],"memo":"","payee":10,"transfer":null}','{"account":1,"amount":-65000,"cleared":"reconciled","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-65000,"category":7}],"memo":"","payee":10,"transfer":null}');
INSERT INTO application_rows VALUES(20,3,'transaction',2,'{"account":1,"amount":5000000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":2,"kind":"opening","lines":[{"amount":5000000,"category":0}],"memo":"","payee":null,"transfer":null}','{"account":1,"amount":5000000,"cleared":"reconciled","date":"2026-12-15","deleted":null,"id":2,"kind":"opening","lines":[{"amount":5000000,"category":0}],"memo":"","payee":null,"transfer":null}');
INSERT INTO application_rows VALUES(20,4,'transaction',9,'{"account":1,"amount":-120000,"cleared":"cleared","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}','{"account":1,"amount":-120000,"cleared":"reconciled","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(20,5,'account',1,'{"added":"2026-12-15","closed":false,"id":1,"kind":"current","name":"Current account","on_budget":true,"position":0,"reconciled":null}','{"added":"2026-12-15","closed":false,"id":1,"kind":"current","name":"Current account","on_budget":true,"position":0,"reconciled":"2026-12-15"}');
INSERT INTO application_rows VALUES(21,0,'transaction',14,'{"account":3,"amount":100000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":14,"kind":"normal","lines":[],"memo":"","payee":null,"transfer":{"account":1,"transaction":13}}','{"account":3,"amount":100000,"cleared":"reconciled","date":"2026-12-15","deleted":null,"id":14,"kind":"normal","lines":[],"memo":"","payee":null,"transfer":{"account":1,"transaction":13}}');
INSERT INTO application_rows VALUES(21,1,'transaction',4,'{"account":3,"amount":200000,"cleared":"cleared","date":"2026-12-15","deleted":null,"id":4,"kind":"opening","lines":[{"amount":200000,"category":0}],"memo":"","payee":null,"transfer":null}','{"account":3,"amount":200000,"cleared":"reconciled","date":"2026-12-15","deleted":null,"id":4,"kind":"opening","lines":[{"amount":200000,"category":0}],"memo":"","payee":null,"transfer":null}');
INSERT INTO application_rows VALUES(21,2,'transaction',17,NULL,'{"account":3,"amount":-10000,"cleared":"reconciled","date":"2026-12-15","deleted":null,"id":17,"kind":"adjustment","lines":[{"amount":-10000,"category":0}],"memo":"","payee":null,"transfer":null}');
INSERT INTO application_rows VALUES(21,3,'account',3,'{"added":"2026-12-15","closed":false,"id":3,"kind":"cash","name":"Cash","on_budget":true,"position":1,"reconciled":null}','{"added":"2026-12-15","closed":false,"id":3,"kind":"cash","name":"Cash","on_budget":true,"position":1,"reconciled":"2026-12-15"}');
INSERT INTO application_rows VALUES(22,0,'transaction',9,'{"account":1,"amount":-120000,"cleared":"reconciled","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}','{"account":1,"amount":-130000,"cleared":"cleared","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-130000,"category":6}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(23,0,'transaction',9,'{"account":1,"amount":-130000,"cleared":"cleared","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-130000,"category":6}],"memo":"","payee":8,"transfer":null}','{"account":1,"amount":-120000,"cleared":"reconciled","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(24,0,'transaction',18,NULL,'{"account":1,"amount":-30000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":18,"kind":"normal","lines":[{"amount":-30000,"category":6}],"memo":"","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(25,0,'transaction',9,'{"account":1,"amount":-120000,"cleared":"reconciled","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"","payee":8,"transfer":null}','{"account":1,"amount":-120000,"cleared":"reconciled","date":"2026-12-10","deleted":null,"id":9,"kind":"normal","lines":[{"amount":-120000,"category":6}],"memo":"Fruit\nfor the week","payee":8,"transfer":null}');
INSERT INTO application_rows VALUES(26,0,'payee',8,'{"hidden":false,"id":8,"name":"Market"}','{"hidden":false,"id":8,"name":"Central market"}');
INSERT INTO application_rows VALUES(27,0,'transaction',16,'{"account":3,"amount":-10000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":16,"kind":"normal","lines":[{"amount":-10000,"category":null}],"memo":"","payee":15,"transfer":null}','{"account":3,"amount":-10000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":16,"kind":"normal","lines":[{"amount":-10000,"category":null}],"memo":"","payee":10,"transfer":null}');
INSERT INTO application_rows VALUES(27,1,'payee',15,'{"hidden":false,"id":15,"name":"Kiosk"}',NULL);
INSERT INTO application_rows VALUES(28,0,'transaction',19,NULL,'{"account":1,"amount":-20000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":19,"kind":"normal","lines":[],"memo":"For the bakery","payee":null,"transfer":{"account":3,"transaction":20}}');
INSERT INTO application_rows VALUES(28,1,'transaction',20,NULL,'{"account":3,"amount":20000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":20,"kind":"normal","lines":[],"memo":"For the bakery","payee":null,"transfer":{"account":1,"transaction":19}}');
INSERT INTO application_rows VALUES(29,0,'transaction',11,'{"account":1,"amount":-65000,"cleared":"reconciled","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-65000,"category":7}],"memo":"","payee":10,"transfer":null}','{"account":1,"amount":-65000,"cleared":"reconciled","date":"2026-12-15","deleted":null,"id":11,"kind":"normal","lines":[{"amount":-65000,"category":7}],"memo":"Bread","payee":10,"transfer":null}');
INSERT INTO application_rows VALUES(30,0,'transaction',16,'{"account":3,"amount":-10000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":16,"kind":"normal","lines":[{"amount":-10000,"category":null}],"memo":"","payee":10,"transfer":null}','{"account":3,"amount":-10000,"cleared":"uncleared","date":"2026-12-15","deleted":null,"id":16,"kind":"normal","lines":[{"amount":-10000,"category":null}],"memo":"Bakery","payee":10,"transfer":null}');
CREATE TABLE connections (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    token_hash TEXT UNIQUE,
    created INTEGER NOT NULL,
    last_used INTEGER,
    revoked INTEGER
) STRICT;
CREATE TABLE admin_log (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    did TEXT NOT NULL
) STRICT;
INSERT INTO admin_log VALUES(1,1797375981,'Checked the books: everything adds up');
INSERT INTO admin_log VALUES(2,1797375989,'Checked the books: everything adds up');
CREATE INDEX transactions_by_date ON transactions (date, id) WHERE deleted IS NULL;
CREATE INDEX transactions_by_account ON transactions (account_id, date, id) WHERE deleted IS NULL;
CREATE INDEX transactions_by_payee ON transactions (payee_id, date, id) WHERE deleted IS NULL;
CREATE INDEX transactions_to_clear ON transactions (account_id, cleared, date, id)
    WHERE deleted IS NULL AND cleared <> 'reconciled';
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
PRAGMA user_version = 1;
