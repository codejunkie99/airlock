import runpy,sqlite3,json,tempfile
from pathlib import Path
m=runpy.run_path(str(Path(__file__).with_name("request-meter.py")))
db=sqlite3.connect(":memory:")
db.executescript(m["SCHEMA"])
rates={"models":{"demo":{"input_per_m":8,"cached_read_per_m":0.4,"cache_write_per_m":10,"output_per_m":40}}}
rows={
"codex":dict(timestamp="2026-12-16T00:00:00Z",type="token_usage_record",payload=dict(response_id="r",model="demo",usage=dict(input_tokens=1000,cached_input_tokens=900,output_tokens=50,total_tokens=1050))),
"opencode":dict(_ts=100,_id="m",model=dict(id="demo"),finish="stop",tokens=dict(input=100,output=50,cache=dict(read=900,write=0)))}
for _ in range(2):
    for c,r in rows.items():
        m["record"](db,c,"test",r,rates,0)
out=db.execute("select client,fresh_tokens,cached_input_tokens,est_request_usd from request_savings").fetchall()
assert len(out)==2 and all(r[1:]==(100,900,0.00316) for r in out),out
legacy = dict(ts=100, tool="batch", sent_b=8000, effective_raw_b=100000, web_raw_b=90000)
direct = dict(ts=101, tool="batch", sent_b=8000, effective_raw_b=300000, baseline_b=30100, event_id="test")
for row in (legacy,direct,direct):
    m["record"](db,"metrics","test",row,rates,0)
assert db.execute("select saved from metrics order by ts").fetchall()==[(2000,),(22100,)]
with tempfile.TemporaryDirectory() as temp:
    home=Path(temp)
    m["read_sql"].__globals__["HOME"]=home
    path=home/".local/share/opencode/opencode.db"
    path.parent.mkdir(parents=True)
    with sqlite3.connect(path) as o:
        o.execute("create table message(id,time_created,time_updated,data)")
        for mid in ("abc","def"):
            o.execute("insert into message values(?,100,100,?)",(mid,json.dumps({k:v for k,v in rows["opencode"].items() if not k.startswith("_")})))
    for _ in range(2):
        m["read_sql"](db,rates,0)
    assert db.execute("select count(*) from requests where client='opencode'").fetchone()[0]==3
print("Passed mixed cache prices, duplicate replay, both client formats and the OpenCode database reader")

price = runpy.run_path(str(Path(__file__).with_name("github-pricing.py")))["price"]
assert price(rates["models"], [("codex","demo",0,100,0)], None, 2) == (0.4,1)
assert price(rates["models"], [("codex","demo",100,800,100)], None, 2) == (2.12,1)
print("Passed cache-only and mixed pricing")
