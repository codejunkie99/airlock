"""Incremental local request meter. Persist only hashed IDs and accounting metadata."""
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import sqlite3
import subprocess
import sys
import time

HOME = Path.home()
ROOT = HOME / "Library/Application Support/Airlock"
LABEL = "com.airlock.request-meter"
SCHEMA = """
CREATE TABLE IF NOT EXISTS files(id TEXT PRIMARY KEY, inode INTEGER, pos INTEGER);
CREATE TABLE IF NOT EXISTS settings(start_ms INTEGER);
CREATE TABLE IF NOT EXISTS metrics(id TEXT PRIMARY KEY, ts INTEGER, tool TEXT, sent INTEGER, saved INTEGER);
CREATE INDEX IF NOT EXISTS metrics_time ON metrics(ts);
CREATE TABLE IF NOT EXISTS calls(id TEXT PRIMARY KEY, turn TEXT, ts INTEGER, tool TEXT,
 sent INTEGER, request TEXT, metric TEXT UNIQUE);
CREATE INDEX IF NOT EXISTS pending ON calls(turn,request);
CREATE TABLE IF NOT EXISTS requests(id TEXT PRIMARY KEY, ts INTEGER, client TEXT, model TEXT,
 input_tokens INTEGER, cached_input_tokens INTEGER, cache_write_tokens INTEGER,
 output_tokens INTEGER, reasoning_tokens INTEGER, total_tokens INTEGER,
 input_usd_per_million REAL, price_checked_ms INTEGER);
CREATE TABLE IF NOT EXISTS sql_marks(id TEXT PRIMARY KEY,last INTEGER);
CREATE TABLE IF NOT EXISTS hermes_totals(id TEXT PRIMARY KEY,model TEXT,calls INTEGER,
 fresh INTEGER,reads INTEGER,writes INTEGER,outputs INTEGER,last_seen REAL);
CREATE TABLE IF NOT EXISTS rates(id TEXT PRIMARY KEY,read_rate REAL,write_rate REAL,output_rate REAL);
DROP VIEW IF EXISTS request_savings;
CREATE VIEW IF NOT EXISTS usage_cost AS
 SELECT r.*,p.read_rate,p.write_rate,p.output_rate,
 CASE WHEN r.client='codex' THEN r.input_tokens-r.cached_input_tokens-coalesce(r.cache_write_tokens,0)
 ELSE r.input_tokens END AS fresh_tokens
 FROM requests r LEFT JOIN rates p ON p.id=r.id;
CREATE VIEW request_savings AS
 WITH priced AS (
 SELECT u.*,
 (fresh_tokens*input_usd_per_million +
 CASE WHEN cached_input_tokens=0 THEN 0 ELSE cached_input_tokens*read_rate END +
 CASE WHEN coalesce(cache_write_tokens,0)=0 THEN 0 ELSE cache_write_tokens*write_rate END) AS input_cost_micro,
 fresh_tokens+cached_input_tokens+coalesce(cache_write_tokens,0) AS context_tokens
 FROM usage_cost u)
 SELECT r.*,count(c.id) AS airlock_calls,count(m.id) AS matched_calls,
 input_cost_micro/1000000.0 AS est_input_usd,
 (input_cost_micro+(output_tokens+CASE WHEN client='opencode' THEN coalesce(reasoning_tokens,0) ELSE 0 END)*output_rate)/1000000.0 AS est_request_usd,
 sum(m.saved) AS trimmed_bytes, sum(m.saved)/4 AS est_saved_tokens,
 (sum(m.saved)/4)*input_cost_micro/nullif(context_tokens,0)/1000000.0 AS est_saved_usd
 FROM priced r LEFT JOIN calls c ON c.request=r.id LEFT JOIN metrics m ON m.id=c.metric
 GROUP BY r.id;
"""


def digest(*parts):
    return hashlib.sha256(json.dumps(parts).encode()).hexdigest()


def stamp(value):
    return int(dt.datetime.fromisoformat(value.replace("Z", "+00:00")).timestamp()*1000)


def timestamp(value):
    if isinstance(value,(int,float)):
        return int(value if value>1e11 else value*1000)
    return stamp(value)


def external(client, fid, row):
    if client=="opencode":
        t = row["tokens"]
        cache = t.get("cache") or {}
        model = row.get("modelID") or row["model"]["id"]
        if not row.get("finish") and not (row.get("time") or {}).get("completed"):
            return
        return (row["_ts"],model,row["_id"],(t["input"],cache.get("read",0),cache.get("write",0),
               t["output"],t.get("reasoning"),t.get("total")))
    msg = row.get("message") or row
    if not isinstance(msg,dict) or msg.get("role","assistant")!="assistant":
        return
    u = msg.get("usage") or row.get("usage")
    if not u:
        return
    ts = timestamp(row.get("timestamp") or row.get("created") or msg.get("timestamp") or row.get("created_at"))
    model = msg.get("model") or row["model"]
    ident = row.get("id") or msg.get("id") or row.get("request_id") or digest(fid,ts,u)
    if "prompt_tokens" in u:
        hit = u.get("prompt_cache_hit_tokens", (u.get("prompt_tokens_details") or {}).get("cached_tokens"))
        if hit is None and "prompt_cache_miss_tokens" in u:
            hit = u["prompt_tokens"]-u["prompt_cache_miss_tokens"]
        fresh = u["prompt_tokens"]-(hit or 0)
        if u.get("prompt_cache_miss_tokens",fresh)!=fresh:
            return
        counts = (fresh,hit,0,u["completion_tokens"],(u.get("completion_tokens_details") or {}).get("reasoning_tokens"),u.get("total_tokens"))
    elif "input" in u:
        counts = (u["input"],u.get("cacheRead",0),u.get("cacheWrite",0),u["output"],u.get("reasoning"),u.get("totalTokens"))
    else:
        counts = (u["input_tokens"],u.get("cache_read_tokens",u.get("cache_read_input_tokens")),
                  u.get("cache_write_tokens",u.get("cache_creation_input_tokens")),u["output_tokens"],
                  u.get("reasoning_tokens"),u.get("total_tokens"))
    return ts,model,ident,counts


def read_sql(db,prices,start):
    files = [("opencode",HOME/".local/share/opencode/opencode.db"),("hermes",HOME/".hermes/state.db")]
    files.extend(("openclaw",p) for p in (HOME/".openclaw/agents").glob("*/agent/openclaw-agent.sqlite"))
    for client,path in files:
        if not path.is_file():
            continue
        fid = digest(str(path))
        try:
            src = sqlite3.connect(path.as_uri()+"?mode=ro",uri=True,timeout=1)
        except sqlite3.Error:
            continue
        try:
            tables = {r[0] for r in src.execute("SELECT name FROM sqlite_master WHERE type='table'")}
            if client=="hermes":
                if "session_model_usage" not in tables:
                    continue
                for r in src.execute("""SELECT session_id,model,billing_provider,billing_base_url,billing_mode,task,
                    api_call_count,input_tokens,cache_read_tokens,cache_write_tokens,output_tokens,last_seen
                    FROM session_model_usage WHERE last_seen>=?""",(start/1000,)):
                    db.execute("INSERT OR REPLACE INTO hermes_totals VALUES(?,?,?,?,?,?,?,?)",
                               (digest(*r[:6]),r[1],*r[6:]))
                continue
            mark = db.execute("SELECT last FROM sql_marks WHERE id=?",(fid,)).fetchone()
            last = mark[0] if mark else 0
            if client=="opencode":
                table = "session_message" if "session_message" in tables else "message"
                rows = src.execute("SELECT id,time_created,time_updated,data FROM "+table+
                                   " WHERE time_created>=? AND time_updated>=?",(start,max(0,last-1000)))
            else:
                cols = {r[1] for r in src.execute("PRAGMA table_info(transcript_events)")}
                payload = "event_zstd" if "event_zstd" in cols else "NULL"
                for sid,maximum in src.execute("SELECT session_id,max(seq) FROM transcript_events GROUP BY session_id"):
                    cursor = digest(fid,sid)
                    previous = db.execute("SELECT last FROM sql_marks WHERE id=?",(cursor,)).fetchone()
                    if previous and previous[0]>=maximum:
                        continue
                    for seq,raw,compressed in src.execute("SELECT seq,event_json,"+payload+
                            " FROM transcript_events WHERE session_id=? AND seq>? ORDER BY seq",(sid,previous[0] if previous else -1)):
                        try:
                            if not raw and compressed:
                                raw = subprocess.check_output([str(HOME/".local/node/bin/node"),"-e",
                                    "process.stdout.write(require('node:zlib').zstdDecompressSync(require('node:fs').readFileSync(0),{maxOutputLength:16777216}))"],
                                    input=compressed,timeout=5,stderr=subprocess.DEVNULL)
                            record(db,client,cursor,json.loads(raw),prices,start)
                        except (ValueError,TypeError,KeyError,AttributeError,OSError,subprocess.SubprocessError):
                            continue
                    db.execute("INSERT OR REPLACE INTO sql_marks VALUES(?,?)",(cursor,maximum))
                continue
            for r in rows:
                last = max(last,r[2])
                try:
                    raw = r[3]
                    obj = json.loads(raw)
                    if client=="opencode":
                        obj.update(_id=r[0],_ts=r[1])
                    record(db,client,fid,obj,prices,start)
                except (ValueError,TypeError,KeyError,AttributeError,OSError,subprocess.SubprocessError):
                    continue
            db.execute("INSERT OR REPLACE INTO sql_marks VALUES(?,?)",(fid,last))
        except sqlite3.Error:
            continue
        finally:
            src.close()


def record(db, client, file_id, row, prices, start):
    if client == "metrics":
        ts = row["ts"]
        if ts >= start:
            sent = row["sent_b"]
            db.execute("INSERT OR IGNORE INTO metrics VALUES(?,?,?,?,?)",
                       (digest(ts, row.get("op_sig"), sent, row["effective_raw_b"]), ts,
                        row["tool"], sent, max(0, row["effective_raw_b"]-sent)))
        return
    turn = None
    if client == "codex":
        p = row.get("payload") or {}
        turn = digest(p.get("thread_id"), p.get("turn_id"))
        if row.get("type") == "event_msg" and p.get("type") == "item_completed":
            item = p.get("item") or {}
            if item.get("server") != "airlock" or not item.get("id") or not p.get("turn_id"):
                return
            ts = p["completed_at_ms"]
            if ts < start:
                return
            content = (item.get("result") or {}).get("content", [])
            size = sum(len(c.get("text","").encode()) for c in content)
            tool = {"run_batch":"batch","run":"run","session":"session"}.get(item.get("tool"))
            if tool and size:
                db.execute("INSERT OR IGNORE INTO calls VALUES(?,?,?,?,?,NULL,NULL)",
                           (digest(turn,item["id"]),turn,ts,tool,size))
            return
        if row.get("type") != "token_usage_record" or not p.get("response_id"):
            return
        ts, model, u = stamp(row["timestamp"]), p["model"], p["usage"]
        key = digest(client,p["response_id"])
        counts = (u["input_tokens"], u.get("cached_input_tokens"), u.get("cache_write_input_tokens"),
                  u["output_tokens"], u.get("reasoning_output_tokens"), u["total_tokens"])
    elif client in ("opencode","openclaw","hermes","deepseek"):
        result = external(client,file_id,row)
        if result is None:
            return
        ts,model,ident,counts = result
        key = digest(client,ident)
    elif client == "claude":
        if row.get("type") != "assistant" or row.get("isApiErrorMessage"):
            return
        msg = row["message"]
        ident = row.get("requestId") or msg.get("id")
        if not ident or msg.get("model") == "<synthetic>":
            return
        ts, model, u = stamp(row["timestamp"]), msg["model"], msg["usage"]
        key = digest(client,ident)
        counts = (u["input_tokens"], u.get("cache_read_input_tokens"), u.get("cache_creation_input_tokens"),
                  u["output_tokens"], None, u.get("total_tokens"))
    else:
        if row.get("type") != "PLANNER_RESPONSE" or row.get("status") != "DONE":
            return
        ts, model = stamp(row["created_at"]), row["model"]
        key = digest(client,file_id,row["step_index"],ts)
        counts = (row["input_tokens"],row.get("cache_read_tokens"),None,row["output_tokens"],None,row.get("total_tokens"))
    if ts < start or not isinstance(model,str) or not model or len(model)>160:
        return
    if any(v is not None and (type(v) is not int or v < 0) for v in counts):
        return
    models = prices.get("models",{})
    base = re.sub(r"-(high|xhigh|medium|low|minimal)$","",model.lower())
    entry = models.get(model.lower()) or models.get(base) or models.get(base.split("/")[-1],{})
    rate = entry.get("input_per_m")
    db.execute("INSERT OR IGNORE INTO rates VALUES(?,?,?,?)",
               (key,entry.get("cached_read_per_m"),entry.get("cache_write_per_m"),entry.get("output_per_m")))
    db.execute("""INSERT INTO requests VALUES(?,?,?,?,?,?,?,?,?,?,?,?)
      ON CONFLICT(id) DO UPDATE SET output_tokens=excluded.output_tokens,
        input_tokens=excluded.input_tokens, cached_input_tokens=excluded.cached_input_tokens,
        cache_write_tokens=excluded.cache_write_tokens,total_tokens=excluded.total_tokens
      WHERE excluded.client='claude' AND excluded.output_tokens>=requests.output_tokens""",
      (key,ts,client,model,*counts,rate,prices.get("checked_at_ms") if rate is not None else None))
    if turn and p.get("turn_id"):
        db.execute("UPDATE calls SET request=? WHERE turn=? AND request IS NULL AND ts<=?",(key,turn,ts))


def sources():
    yield "metrics", ROOT / "metrics.jsonl"
    for client, base, glob in [
        ("deepseek",".deepseek","**/*.jsonl"),
        ("deepseek",".deepseek-harness","**/*.jsonl"),
        ("hermes",".hermes/sessions","**/*.jsonl"),
        ("openclaw",".openclaw/agents","*/sessions/*.jsonl"),
        ("codex",".codex/sessions","*/*/*/*.jsonl"),
        ("claude",".claude/projects","**/*.jsonl"),
        ("antigravity",".gemini/antigravity/brain","*/.system_generated/logs/transcript.jsonl")]:
        for path in (HOME/base).glob(glob):
            yield client,path


def scan(db):
    if db.execute("PRAGMA user_version").fetchone()[0]<2:
        db.executescript("BEGIN;"+SCHEMA+"PRAGMA user_version=2; COMMIT;")
    initial = db.execute("SELECT start_ms FROM settings").fetchone()
    start = initial[0] if initial else int(time.time()*1000)
    if not initial:
        db.execute("INSERT INTO settings VALUES(?)",(start,))
    try:
        prices = json.loads((ROOT/"pricing.json").read_bytes())
    except (OSError,ValueError):
        prices = {}
    for key,model in db.execute("SELECT id,model FROM requests WHERE id NOT IN (SELECT id FROM rates WHERE read_rate IS NOT NULL)").fetchall():
        entry = prices.get("models",{}).get(re.sub(r"-(high|xhigh|medium|low|minimal)$","",model.lower()),{})
        db.execute("INSERT OR REPLACE INTO rates VALUES(?,?,?,?)",(key,entry.get("cached_read_per_m"),entry.get("cache_write_per_m"),entry.get("output_per_m")))
    read_sql(db,prices,start)
    for client,path in sources():
        try:
            stat = path.stat()
            if stat.st_mtime_ns//1000000 < start:
                continue
            fid = digest(str(path))
            cursor = db.execute("SELECT inode,pos FROM files WHERE id=?",(fid,)).fetchone()
            pos = cursor[1] if cursor and cursor[0]==stat.st_ino and cursor[1]<=stat.st_size else 0
            if not initial:
                pos = stat.st_size
            if pos==stat.st_size and cursor:
                continue
            with path.open("rb") as f:
                f.seek(pos)
                while True:
                    line = f.readline()
                    if not line.endswith(b"\n"):
                        break
                    pos = f.tell()
                    if client=="codex" and b"token_usage_record" not in line and b"McpToolCall" not in line:
                        continue
                    try:
                        record(db,client,fid,json.loads(line),prices,start)
                    except (ValueError,KeyError,TypeError,AttributeError,OverflowError):
                        continue
            db.execute("INSERT OR REPLACE INTO files VALUES(?,?,?)",(fid,stat.st_ino,pos))
        except OSError:
            continue
    for cid,ts,tool,size in db.execute("SELECT id,ts,tool,sent FROM calls WHERE metric IS NULL AND ts>?",
                                        (int(time.time()*1000)-86400000,)).fetchall():
        candidates = db.execute("SELECT id FROM metrics WHERE ts BETWEEN ? AND ? AND tool=? AND sent=?",
                                (ts-100,ts+2,tool,size)).fetchall()
        if len(candidates)==1:
            db.execute("UPDATE OR IGNORE calls SET metric=? WHERE id=?",(candidates[0][0],cid))
    db.execute("DELETE FROM metrics WHERE ts<? AND id NOT IN (SELECT metric FROM calls WHERE metric IS NOT NULL)",
               (int(time.time()*1000)-86400000,))


def main():
    os.umask(0o077)
    ROOT.mkdir(parents=True, exist_ok=True)
    with sqlite3.connect(ROOT/"requests.sqlite3",timeout=20) as db:
        scan(db)
        report = {}
        for client,n,fresh,reads,writes,output,cost,priced in db.execute("""
            SELECT client,count(*),sum(fresh_tokens),sum(cached_input_tokens),sum(cache_write_tokens),
            sum(output_tokens),sum(est_request_usd),count(est_request_usd) FROM request_savings GROUP BY client"""):
            model = db.execute("SELECT model FROM requests WHERE client=? ORDER BY ts DESC LIMIT 1",(client,)).fetchone()[0]
            detail = f"{n:,} responses · {fresh or 0:,} fresh · {reads or 0:,} cached · {writes or 0:,} writes · {output or 0:,} output"
            if cost is not None:
                detail += f" · ~${cost:.4f}" + (" (partial)" if priced<n else "")
            report[client] = [model,detail]
        if "hermes" not in report:
            counts = db.execute("SELECT sum(calls),sum(fresh),sum(reads),sum(writes) FROM hermes_totals").fetchone()
            if counts[0]:
                report["hermes"] = ["Session totals",f"{counts[0]:,} calls · {counts[1]:,} fresh · {counts[2]:,} cached · {counts[3]:,} writes"]
        summary = ROOT/"request-summary.json"
        data = json.dumps(report)
        if not summary.exists() or summary.read_text()!=data:
            tmp = summary.with_suffix(".tmp")
            tmp.write_text(data)
            os.replace(tmp,summary)
        if "--report" in sys.argv:
            db.row_factory = sqlite3.Row
            for row in db.execute("SELECT * FROM request_savings ORDER BY ts DESC LIMIT 10"):
                print(json.dumps(dict(row)))
        latest = db.execute("""SELECT model,fresh_tokens,cached_input_tokens,output_tokens,
            est_saved_usd,ts FROM request_savings WHERE matched_calls>0 AND fresh_tokens IS NOT NULL ORDER BY ts DESC LIMIT 1""").fetchone()
        if latest:
            model,inputs,cached,outputs,usd,ts = latest
            when = dt.datetime.fromtimestamp(ts/1000).strftime("%b %d %H:%M:%S")
            text = f"Latest linked Codex request · {when}\n{model} · {inputs:,} fresh"
            if cached is not None:
                text += f" · {cached:,} cached"
            text += f" · {outputs:,} output"
            if usd is not None:
                text += f"\nEstimated savings on matched results: ${usd:.5f}"
            path = ROOT/"latest-request.txt"
            if not path.exists() or path.read_text()!=text:
                tmp = path.with_suffix(".tmp")
                tmp.write_text(text)
                os.replace(tmp,path)
    if "--install" in sys.argv:
        script = ROOT/"request-meter.py"
        script.write_bytes(Path(__file__).read_bytes())
        plist = HOME/"Library/LaunchAgents"/(LABEL+".plist")
        plist.parent.mkdir(parents=True, exist_ok=True)
        plist.write_bytes(plistlib.dumps(dict(Label=LABEL,RunAtLoad=True,StartInterval=30,
            ProgramArguments=["/usr/bin/python3",str(script)],ProcessType="Background")))
        domain = "gui/"+str(os.getuid())
        subprocess.run(["launchctl","bootout",domain+"/"+LABEL],stderr=subprocess.DEVNULL)
        subprocess.run(["launchctl","bootstrap",domain,str(plist)],check=True)


if __name__=="__main__":
    main()
