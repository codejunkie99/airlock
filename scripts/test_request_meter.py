import runpy,sqlite3,json,tempfile
from pathlib import Path
m=runpy.run_path(str(Path(__file__).with_name("request-meter.py")))
db=sqlite3.connect(":memory:")
db.executescript(m["SCHEMA"])
rates={"models":{"demo":{"input_per_m":8,"cached_read_per_m":0.4,"cache_write_per_m":10,"output_per_m":40}}}
rows={
"deepseek":dict(created=100,id="d",model="demo",usage=dict(prompt_tokens=1000,prompt_cache_hit_tokens=900,prompt_cache_miss_tokens=100,completion_tokens=50)),
"openclaw":dict(timestamp=100,id="o",message=dict(role="assistant",model="demo",usage=dict(input=100,cacheRead=900,cacheWrite=0,output=50))),
"hermes":dict(timestamp=100,id="h",model="demo",usage=dict(input_tokens=100,cache_read_tokens=900,output_tokens=50)),
"codex":dict(timestamp="2026-12-16T00:00:00Z",type="token_usage_record",payload=dict(response_id="r",model="demo",usage=dict(input_tokens=1000,cached_input_tokens=900,output_tokens=50,total_tokens=1050))),
"opencode":dict(_ts=100,_id="m",model=dict(id="demo"),finish="stop",tokens=dict(input=100,output=50,cache=dict(read=900,write=0)))}
for _ in range(2):
    for c,r in rows.items():
        m["record"](db,c,"test",r,rates,0)
out=db.execute("select client,fresh_tokens,cached_input_tokens,est_request_usd from request_savings").fetchall()
assert len(out)==5 and all(r[1:]==(100,900,0.00316) for r in out),out
with tempfile.TemporaryDirectory() as temp:
    home=Path(temp)
    m["read_sql"].__globals__["HOME"]=home
    path=home/".hermes/state.db"
    path.parent.mkdir()
    with sqlite3.connect(path) as h:
        h.execute("create table session_model_usage(session_id,model,billing_provider,billing_base_url,billing_mode,task,api_call_count,input_tokens,cache_read_tokens,cache_write_tokens,output_tokens,last_seen)")
        h.execute("insert into session_model_usage values('s','demo','','','','',3,150,870,20,5,100)")
    path=home/".openclaw/agents/main/agent/openclaw-agent.sqlite"
    path.parent.mkdir(parents=True)
    with sqlite3.connect(path) as o:
        o.execute("create table transcript_events(session_id,seq,event_json)")
        for sid in ("abc","def"):
            o.execute("insert into transcript_events values(?,1,?)",(sid,json.dumps(dict(rows["openclaw"],id=sid))))
    for _ in range(2):
        m["read_sql"](db,rates,0)
    assert db.execute("select calls,reads from hermes_totals").fetchall()==[(3,870)]
    assert db.execute("select count(*) from requests where client='openclaw'").fetchone()[0]==3
print("Passed mixed cache prices, duplicate replay, five client formats, independent OpenClaw sessions and Hermes totals")

price = runpy.run_path(str(Path(__file__).with_name("github-pricing.py")))["price"]
assert price(rates["models"], [("codex","demo",0,100,0)], None, 2) == (0.4,1)
assert price(rates["models"], [("codex","demo",100,800,100)], None, 2) == (2.12,1)
print("Passed cache-only and mixed pricing")
