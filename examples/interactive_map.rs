#![allow(dead_code)] // Also included by the independent HTTP regression tests.
use hoi4_data_engine::{
    history::Date,
    interactive::{CountryInspection, OriginalMapSession, ProvinceInspection, RouteStatus},
    navigation::PathLayer,
    scheduler::{CivilCalendar, DateLabel, LeapPolicy},
};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    time::{Duration, Instant},
};

const MAX_HEADER: usize = 8192;
const MAX_BODY: usize = 1024;
const PAGE: &str = r#"<!doctype html>
<html lang="ru"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>HOI4 · Rust map lab</title>
<style>
:root{color-scheme:dark;--bg:#11171d;--panel:#1a242d;--line:#334652;--accent:#d5b778;--muted:#9eb1bd}*{box-sizing:border-box}body{margin:0;font:14px system-ui,sans-serif;background:var(--bg);color:#e6edf3}header{height:auto;padding:14px 22px;border-bottom:1px solid var(--line);display:flex;align-items:center;justify-content:space-between;gap:18px;flex-wrap:wrap}h1{font-size:20px;margin:0;color:var(--accent);letter-spacing:.06em}small,p{color:var(--muted)}p{line-height:1.55;margin:8px 0}main{display:grid;grid-template-columns:minmax(0,1fr) 340px;gap:12px;padding:12px;height:calc(100vh - 76px)}section,aside{min-width:0;background:var(--panel);border:1px solid var(--line);border-radius:12px;overflow:hidden}section{display:flex;flex-direction:column}.tools,.card{padding:12px;border-bottom:1px solid var(--line)}.tools{display:flex;gap:8px;align-items:center;flex-wrap:wrap}.viewport{flex:1;overflow:auto;background:#0b1721;position:relative;min-height:200px}#mapBox{position:relative;display:block;min-width:100%}#mapBox img{display:block;width:100%;height:auto;cursor:crosshair;user-select:none}canvas{position:absolute;inset:0;width:100%;height:100%;pointer-events:none}aside{overflow:auto}h2{font-size:15px;margin:0 0 10px;color:var(--accent)}button,select,input{font:inherit;color:inherit;background:#263946;border:1px solid #536977;border-radius:6px;padding:8px 10px}button{cursor:pointer}button:hover{border-color:var(--accent)}button:disabled{opacity:.5;cursor:wait}input{width:85px}select{max-width:100%}.big{font-size:22px;font-weight:700;color:var(--accent);font-variant-numeric:tabular-nums}dl{margin:5px 0;display:grid;grid-template-columns:1fr 1.2fr;gap:6px}dt{color:var(--muted)}dd{margin:0;overflow-wrap:anywhere}.error{color:#ffb2a8;min-height:22px;white-space:pre-wrap;overflow-wrap:anywhere}.badge{border:1px solid #5a6a73;padding:5px 9px;border-radius:20px;color:#c0d3de}.row{display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin:8px 0}@media(max-width:850px){main{height:auto;grid-template-columns:1fr}.viewport{height:55vh;flex:auto}}
</style></head><body>
<header><div><h1>HOI4 // RUST MAP LAB</h1><small>Оригинальные данные · локальный прототип · не игровая симуляция</small></div><div id="clock" class="big">Загрузка…</div><span class="badge">1936.1.1 · явный григорианский календарь</span></header>
<main><section><div class="tools"><button id="zin">+</button><button id="zout">−</button><button id="fit">Вписать карту</button><span class="badge">Клик по провинции — данные</span><small id="dimensions"></small></div><div class="viewport" id="view"><div id="mapBox"><img id="map" src="/map.bmp" alt="Политическая карта из установленной игры"><canvas id="overlay"></canvas></div></div></section>
<aside><div class="card"><h2>Страна</h2><select id="country"><option value="">Выберите тег</option></select><dl id="countryFacts"></dl><p>Исторические владельцы и доступные факты. Не текущая кампания.</p></div>
<div class="card"><h2>Провинция</h2><dl id="province"><dt>Кликните на карту</dt></dl><div class="row"><button id="start">Старт здесь</button><button id="end">Финиш здесь</button></div></div>
<div class="card"><h2>Статический маршрут</h2><div id="endpoints">Старт: — · Финиш: —</div><div class="row"><label>Часов на ребро <input id="hours" type="number" min="1" max="720" value="6"></label></div><div class="row"><button id="route">Построить</button><button id="clear">Очистить</button></div><dl id="routeFacts"></dl><p>Линия — связи растровых провинций без явно объявленных непроходимых пар, маркер — последний достигнутый узел. Не движение армии, не проверка границ, войны или проходимости.</p></div>
<div class="card"><h2>Явное время</h2><div class="row"><button id="h1">+1 час</button><button id="h24">+24 часа</button></div><p>Только часы и прибытия выбранного маршрута. ИИ, экономика и боевые действия здесь не запускаются.</p><div id="msg" class="error" role="status"></div></div></aside></main>
<script>
'use strict';
const $=id=>document.getElementById(id);let selected=null,from=null,to=null,zoom=1,route=null,busy=false;
function fields(el,items){el.replaceChildren();for(const [key,val] of items){const d=document.createElement('dt'),v=document.createElement('dd');d.textContent=key;v.textContent=val??'Неизвестно';el.append(d,v)}}
async function api(path,data){const opts=data===undefined?{}:{method:'POST',headers:{'Content-Type':'application/x-www-form-urlencoded'},body:new URLSearchParams(data).toString()};const r=await fetch(path,opts),j=await r.json();if(!r.ok)throw Error(j.error||'Ошибка сервера');return j}
function draw(){const c=$('overlay'),m=$('map');if(!m.naturalWidth)return;c.width=m.naturalWidth;c.height=m.naturalHeight;const g=c.getContext('2d');const mark=(point,color,size)=>{if(!point)return;g.fillStyle=color;g.strokeStyle='#10171b';g.lineWidth=6;g.beginPath();g.arc(point[0],point[1],size,0,Math.PI*2);g.fill();g.stroke()};if(route){g.lineWidth=7;g.strokeStyle='#f5cf7a';g.beginPath();let prev=false;for(const p of route.points){if(!p){prev=false;continue}if(prev)g.lineTo(...p);else g.moveTo(...p);prev=true}g.stroke();mark(route.points[route.provinces.indexOf(route.last_arrived)],'#ffffff',17)}mark(from?.center,'#8ee49e',12);mark(to?.center,'#f79a8c',12);mark(selected?.center,'#78cdf6',9)}
function size(){ $('mapBox').style.width=100*zoom+'%'; }
function endpoints(){ $('endpoints').textContent='Старт: '+(from?.id??'—')+' · Финиш: '+(to?.id??'—');draw()}
function show(s){$('clock').textContent=s.label+' · h'+s.clock;route=s.route;fields($('routeFacts'),route?[['Провинций',route.provinces.length],['Достигнута',route.last_arrived],['Следующее прибытие',route.next_arrival??'—'],['Маршрут',route.complete?'Завершён':'В пути']]:[['Маршрут','Не выбран']]);draw()}
async function action(fn){if(busy)return;busy=true;$('msg').textContent='';try{await fn()}catch(e){$('msg').textContent=e.message}finally{busy=false}}
$('zin').onclick=()=>{zoom=Math.min(8,zoom*1.5);size()};$('zout').onclick=()=>{zoom=Math.max(1,zoom/1.5);size()};$('fit').onclick=()=>{zoom=1;size()};
$('map').onload=()=>{ $('dimensions').textContent=$('map').naturalWidth+' × '+$('map').naturalHeight;draw() };
$('map').onclick=e=>action(async()=>{const r=$('map').getBoundingClientRect(),x=Math.floor((e.clientX-r.left)*$('map').naturalWidth/r.width),y=Math.floor((e.clientY-r.top)*$('map').naturalHeight/r.height);selected=await api('/api/inspect?x='+x+'&y='+y);fields($('province'),[['ID',selected.id],['Тип',selected.kind],['Местность',selected.terrain],['Область',selected.state_name],['ID области',selected.state_id],['Владелец',selected.owner],['Категория области',selected.category],['Население области',selected.state_manpower],['Пикселей',selected.pixels]]);draw()});
$('country').onchange=()=>action(async()=>{if(!$('country').value)return;const c=await api('/api/country',{tag:$('country').value});fields($('countryFacts'),[['Тег',c.tag],['Правительство',c.government],['Стабильность',c.stability],['Поддержка войны',c.war_support],['Полит. очки',c.political_power],['Людские ресурсы',c.manpower],['Исследовательских ячеек (всего)',c.research_slots],['Областей во владении',c.states]])});
$('start').onclick=()=>{if(selected){from=selected;endpoints()}};$('end').onclick=()=>{if(selected){to=selected;endpoints()}};
$('route').onclick=()=>action(async()=>{if(!from||!to)throw Error('Выберите старт и финиш');show(await api('/api/route',{from:from.id,to:to.id,hours:$('hours').value}))});
$('clear').onclick=()=>action(async()=>{show(await api('/api/clear',{}));from=null;to=null;endpoints()});
for(const [id,h] of [['h1',1],['h24',24]])$(id).onclick=()=>action(async()=>show(await api('/api/advance',{hours:h})));
action(async()=>{for(const tag of (await api('/api/countries')).tags){const o=document.createElement('option');o.value=tag;o.textContent=tag;$('country').append(o)}show(await api('/api/status'));});
</script></body></html>"#;

#[derive(Debug)]
pub struct Request<'a> {
    pub path: &'a str,
    pub query: &'a str,
    pub body: &'a str,
}

fn decimal<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err("expected unsigned decimal".into());
    }
    s.parse().map_err(|_| "number out of range".into())
}

pub fn parse_fields<'a>(
    text: &'a str,
    expected: &[&str],
) -> Result<BTreeMap<&'a str, &'a str>, String> {
    let mut fields = BTreeMap::new();
    if !text.is_empty() {
        for row in text.split('&') {
            let (key, value) = row.split_once('=').ok_or("expected key=value")?;
            if !expected.contains(&key)
                || value.is_empty()
                || !value.bytes().all(|b| b.is_ascii_alphanumeric())
                || fields.insert(key, value).is_some()
            {
                return Err("unexpected, duplicate, or malformed form field".into());
            }
        }
    }
    if fields.len() != expected.len() {
        return Err("missing form field".into());
    }
    Ok(fields)
}

pub fn parse_request<'a>(raw: &'a [u8], host: &str) -> Result<Request<'a>, String> {
    let text = std::str::from_utf8(raw).map_err(|_| "invalid HTTP encoding")?;
    let (head, body) = text.split_once("\r\n\r\n").ok_or("incomplete header")?;
    if head.len() > MAX_HEADER || body.len() > MAX_BODY || !head.is_ascii() || !body.is_ascii() {
        return Err("request too large or invalid".into());
    }
    let mut lines = head.split("\r\n");
    let mut start = lines.next().ok_or("missing request line")?.split(' ');
    let method = start.next().ok_or("missing method")?;
    let uri = start.next().ok_or("missing target")?;
    if start.next() != Some("HTTP/1.1") || start.next().is_some() {
        return Err("expected exact HTTP/1.1 request line".into());
    }
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    let get = matches!(
        path,
        "/" | "/map.bmp" | "/api/countries" | "/api/status" | "/api/inspect"
    );
    let post = matches!(
        path,
        "/api/country" | "/api/route" | "/api/clear" | "/api/advance"
    );
    if !((method == "GET" && get) || (method == "POST" && post))
        || (path != "/api/inspect" && uri.contains('?'))
    {
        return Err("unknown route or method".into());
    }
    let mut headers = BTreeMap::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or("invalid HTTP header")?;
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || value.bytes().any(|b| b < 32 && b != 9 || b == 127)
            || headers
                .insert(name.to_ascii_lowercase(), value.trim())
                .is_some()
        {
            return Err("malformed or duplicate header".into());
        }
    }
    if headers.get("host") != Some(&host)
        || headers.contains_key("transfer-encoding")
        || headers.contains_key("expect")
        || headers
            .get("sec-fetch-site")
            .is_some_and(|site| *site == "cross-site")
    {
        return Err("invalid host or unsupported framing".into());
    }
    let origin = format!("http://{host}");
    if headers.get("origin").is_some_and(|x| *x != origin) {
        return Err("foreign origin".into());
    }
    let length = headers
        .get("content-length")
        .map(|s| decimal::<usize>(s))
        .transpose()?
        .unwrap_or(0);
    if length != body.len() {
        return Err("content length mismatch".into());
    }
    if post
        && (headers.get("origin").map(|x| *x) != Some(origin.as_str())
            || headers.get("content-type") != Some(&"application/x-www-form-urlencoded")
            || !headers.contains_key("content-length"))
    {
        return Err("same-origin form POST required".into());
    }
    if get && !body.is_empty() {
        return Err("GET body not allowed".into());
    }
    Ok(Request { path, query, body })
}

fn read_request(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let start = Instant::now();
    let mut buf = Vec::new();
    let mut chunk = [0; 2048];
    loop {
        if start.elapsed() > Duration::from_secs(5) || buf.len() > MAX_HEADER + MAX_BODY + 4 {
            return Err(io::Error::other("request limit"));
        }
        if let Some(i) = buf.windows(4).position(|x| x == b"\r\n\r\n") {
            if i > MAX_HEADER {
                return Err(io::Error::other("header limit"));
            }
            let header = std::str::from_utf8(&buf[..i]).map_err(io::Error::other)?;
            let lengths: Vec<_> = header
                .split("\r\n")
                .skip(1)
                .filter_map(|l| l.split_once(':'))
                .filter(|(n, _)| n.eq_ignore_ascii_case("content-length"))
                .collect();
            if lengths.len() > 1 {
                return Err(io::Error::other("duplicate content length"));
            }
            let n = lengths
                .first()
                .map(|(_, v)| decimal::<usize>(v.trim()))
                .transpose()
                .map_err(io::Error::other)?
                .unwrap_or(0);
            if n > MAX_BODY {
                return Err(io::Error::other("body limit"));
            }
            if buf.len() >= i + 4 + n {
                return Ok(buf);
            }
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Err(io::Error::other("incomplete request"));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn opt_text(s: Option<&str>) -> String {
    s.map(json_string).unwrap_or("null".into())
}
fn opt_num<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map(|x| x.to_string()).unwrap_or("null".into())
}
fn point(p: Option<(usize, usize)>) -> String {
    p.map(|(x, y)| format!("[{x},{y}]"))
        .unwrap_or("null".into())
}
fn country(c: CountryInspection) -> String {
    let finite = |v: Option<f64>| opt_num(v.filter(|x| x.is_finite()));
    format!(
        r#"{{"tag":{},"government":{},"stability":{},"war_support":{},"political_power":{},"manpower":{},"research_slots":{},"states":{}}}"#,
        json_string(&c.tag),
        opt_text(c.government.as_deref()),
        finite(c.stability),
        finite(c.war_support),
        finite(c.political_power),
        opt_num(c.manpower),
        opt_num(c.research_slots),
        c.declared_owned_states
    )
}
fn province(p: ProvinceInspection) -> String {
    format!(
        r#"{{"id":{},"kind":{},"terrain":{},"state_id":{},"state_name":{},"owner":{},"category":{},"state_manpower":{},"pixels":{},"center":{}}}"#,
        p.id,
        json_string(&p.kind),
        json_string(&p.terrain),
        opt_num(p.state_id),
        opt_text(p.state_name.as_deref()),
        opt_text(p.owner.as_deref()),
        opt_text(p.category.as_deref()),
        opt_num(p.state_manpower),
        p.pixels,
        point(p.center)
    )
}
fn route_json(r: RouteStatus) -> String {
    let points = r
        .points
        .iter()
        .map(|p| point(*p))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"provinces":{:?},"points":[{}],"last_arrived":{},"next_arrival":{},"complete":{}}}"#,
        r.provinces,
        points,
        r.last_arrived_province,
        opt_num(r.next_arrival.map(|x| x.arrive_hour)),
        r.complete
    )
}
fn status(session: &OriginalMapSession) -> String {
    let s = session.status();
    let l = s.label;
    format!(
        r#"{{"clock":{},"label":{},"route":{}}}"#,
        s.clock.0,
        json_string(&format!(
            "{}.{:02}.{:02} {:02}:00",
            l.date.year, l.date.month, l.date.day, l.hour
        )),
        s.route.map(route_json).unwrap_or("null".into())
    )
}
fn dispatch(session: &mut OriginalMapSession, req: Request<'_>) -> Result<String, String> {
    match req.path {
        "/api/countries" => Ok(format!(
            r#"{{"tags":[{}]}}"#,
            session
                .country_tags()
                .iter()
                .map(|x| json_string(x))
                .collect::<Vec<_>>()
                .join(",")
        )),
        "/api/status" => Ok(status(session)),
        "/api/inspect" => {
            let f = parse_fields(req.query, &["x", "y"])?;
            Ok(province(
                session.inspect_pixel(decimal(f["x"])?, decimal(f["y"])?)?,
            ))
        }
        "/api/country" => {
            let f = parse_fields(req.body, &["tag"])?;
            Ok(country(session.select_country(f["tag"])?))
        }
        "/api/route" => {
            let f = parse_fields(req.body, &["from", "to", "hours"])?;
            let hours = decimal::<u64>(f["hours"])?;
            if !(1..=720).contains(&hours) {
                return Err("hours per edge must be 1..=720".into());
            }
            session.start_route(
                decimal(f["from"])?,
                decimal(f["to"])?,
                PathLayer::PhysicalExcludingDeclaredImpassable,
                hours,
            )?;
            Ok(status(session))
        }
        "/api/clear" => {
            parse_fields(req.body, &[])?;
            session.clear_route();
            Ok(status(session))
        }
        "/api/advance" => {
            let f = parse_fields(req.body, &["hours"])?;
            let hours = decimal::<u64>(f["hours"])?;
            if !matches!(hours, 1 | 24) {
                return Err("advance must be 1 or 24 hours".into());
            }
            session.advance_hours(hours, 128)?;
            Ok(status(session))
        }
        _ => Err("unsupported API route".into()),
    }
}
fn respond(stream: &mut TcpStream, code: &str, kind: &str, body: &[u8]) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {code}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nCross-Origin-Resource-Policy: same-origin\r\nContent-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}
fn serve(
    stream: &mut TcpStream,
    host: &str,
    session: &mut OriginalMapSession,
    bmp: &[u8],
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let raw = read_request(stream)?;
    let result = parse_request(&raw, host);
    match result {
        Ok(req) if req.path == "/" => respond(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            PAGE.as_bytes(),
        ),
        Ok(req) if req.path == "/map.bmp" => respond(stream, "200 OK", "image/bmp", bmp),
        other => match other.and_then(|req| dispatch(session, req)) {
            Ok(json) => respond(
                stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            ),
            Err(e) => respond(
                stream,
                "400 Bad Request",
                "application/json; charset=utf-8",
                format!(r#"{{"error":{}}}"#, json_string(&e)).as_bytes(),
            ),
        },
    }
}
fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err("usage: cargo run --release --example interactive_map -- INSTALLATION_ROOT PORT (loopback only)".into());
    }
    let port = decimal::<u16>(args[1].to_str().ok_or("invalid port")?)?;
    if port < 1024 {
        return Err("choose a port 1024..=65535".into());
    }
    let host = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&host).map_err(|e| format!("cannot bind {host}: {e}"))?;
    let date = Date(1936, 1, 1);
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian)
        .map_err(|e| format!("{e:?}"))?;
    let mut session = OriginalMapSession::load(Path::new(&args[0]), date, calendar)?;
    let bmp = session.render_map_bmp()?;
    println!("Local map lab: http://{host}/ (Ctrl+C to stop; no game files written)");
    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                if let Err(e) = serve(&mut stream, &host, &mut session, &bmp) {
                    eprintln!("Local request closed: {e}")
                }
            }
            Err(e) => eprintln!("Accept: {e}"),
        }
    }
    Ok(())
}
