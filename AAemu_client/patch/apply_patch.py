#!/usr/bin/env python3
"""Apply the Ayanad req53->50 patch to a client compact.sqlite3.
Usage: python3 apply_patch.py [path/to/compact.sqlite3]  (default: ../game/db/compact.sqlite3)"""
import sqlite3, sys, os
p = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'game', 'db', 'compact.sqlite3')
sql = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'ayanad_req50.sql')).read()
db = sqlite3.connect(p)
cur = db.executescript(sql)
n = db.execute('SELECT COUNT(*) FROM items WHERE level_requirement=50 AND id IN (SELECT idx FROM localized_texts WHERE tbl_name=\'items\' AND tbl_column_name=\'name\' AND en_us LIKE \'Ayanad%\')').fetchone()[0]
left = db.execute('SELECT COUNT(*) FROM items WHERE level_requirement=53 AND id IN (SELECT idx FROM localized_texts WHERE tbl_name=\'items\' AND tbl_column_name=\'name\' AND en_us LIKE \'Ayanad%\')').fetchone()[0]
db.close()
print(f'{p}: Ayanad rows now req50 = {n}, remaining req53 = {left}')
