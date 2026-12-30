#![allow(dead_code)] // Also included by the independent HTTP regression tests.
use hoi4_data_engine::{
    country::CountryDataset,
    events::Catalog,
    history::Date,
    interactive::{
        CountryInspection, FocusCandidate, FocusDetails, FocusFactInput, OriginalMapSession,
        ProvinceInspection, RouteStatus,
    },
    interactive_units::{project_static_oob_markers, select_static_oob_marker},
    navigation::PathLayer,
    scheduler::{CivilCalendar, DateLabel, LeapPolicy},
    triggers::Truth,
    units::{OobCommand, UnitsDataset},
};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    time::{Duration, Instant},
};

const MAX_HEADER: usize = 8192;
const MAX_BODY: usize = 1024;
const MAX_API_JSON: usize = 256 * 1024;
const MAX_PAGE: usize = 128;

struct Data {
    countries: CountryDataset,
    units: UnitsDataset,
    focus_catalog: Catalog,
    production_catalog: hoi4_data_engine::production::Catalog,
    production: Option<hoi4_data_engine::interactive_economy::InteractiveProductionScenario>,
}
const PAGE: &str = r#"<!doctype html>
<html lang="ru"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>HOI4 · Rust map lab</title>
<style>
:root{color-scheme:dark;--bg:#11171d;--panel:#1a242d;--line:#334652;--accent:#d5b778;--muted:#9eb1bd}*{box-sizing:border-box}body{margin:0;font:14px system-ui,sans-serif;background:var(--bg);color:#e6edf3}header{height:auto;padding:14px 22px;border-bottom:1px solid var(--line);display:flex;align-items:center;justify-content:space-between;gap:18px;flex-wrap:wrap}h1{font-size:20px;margin:0;color:var(--accent);letter-spacing:.06em}small,p{color:var(--muted)}p{line-height:1.55;margin:8px 0}main{display:grid;grid-template-columns:minmax(0,1fr) 340px;gap:12px;padding:12px;height:calc(100vh - 76px)}section,aside{min-width:0;background:var(--panel);border:1px solid var(--line);border-radius:12px;overflow:hidden}section{display:flex;flex-direction:column}.tools,.card{padding:12px;border-bottom:1px solid var(--line)}.tools{display:flex;gap:8px;align-items:center;flex-wrap:wrap}.viewport{flex:1;overflow:auto;background:#0b1721;position:relative;min-height:200px}#mapBox{position:relative;display:block;min-width:100%}#mapBox img{display:block;width:100%;height:auto;cursor:crosshair;user-select:none}canvas{position:absolute;inset:0;width:100%;height:100%;pointer-events:none}aside{overflow:auto}h2{font-size:15px;margin:0 0 10px;color:var(--accent)}button,select,input{font:inherit;color:inherit;background:#263946;border:1px solid #536977;border-radius:6px;padding:8px 10px}button{cursor:pointer}button:hover{border-color:var(--accent)}button:disabled{opacity:.5;cursor:wait}input{width:85px}input[type=text]{width:100%;min-width:100px}input[type=checkbox]{width:auto}#focusFacts label{display:block;margin:7px 0}#focusFacts select{margin-left:8px}#oobRows{max-height:230px;overflow:auto;padding-left:18px;overflow-wrap:anywhere}.source{font-size:12px;overflow-wrap:anywhere;color:var(--muted)}select{max-width:100%}.big{font-size:22px;font-weight:700;color:var(--accent);font-variant-numeric:tabular-nums}dl{margin:5px 0;display:grid;grid-template-columns:1fr 1.2fr;gap:6px}dt{color:var(--muted)}dd{margin:0;overflow-wrap:anywhere}.error{color:#ffb2a8;min-height:22px;white-space:pre-wrap;overflow-wrap:anywhere}.badge{border:1px solid #5a6a73;padding:5px 9px;border-radius:20px;color:#c0d3de}.row{display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin:8px 0}@media(max-width:850px){main{height:auto;grid-template-columns:1fr}.viewport{height:55vh;flex:auto}}
</style></head><body>
<header><div><h1>HOI4 // RUST MAP LAB</h1><small>Оригинальные данные · локальный прототип · не игровая симуляция</small></div><div id="clock" class="big">Загрузка…</div><span class="badge">1936.1.1 · явный григорианский календарь</span></header>
<main><section><div class="tools"><button id="zin">+</button><button id="zout">−</button><button id="fit">Вписать карту</button><span class="badge">Клик по провинции — данные</span><small id="dimensions"></small></div><div class="viewport" id="view"><div id="mapBox"><img id="map" src="/map.bmp" alt="Политическая карта из установленной игры"><canvas id="overlay"></canvas></div></div></section>
<aside><div class="card"><h2>Страна</h2><select id="country"><option value="">Выберите тег</option></select><dl id="countryFacts"></dl><p>Исторические владельцы и доступные факты. Не текущая кампания.</p></div>
<div class="card"><h2>Экономические факты</h2><dl id="economyFacts"><dt>Выберите страну</dt></dl><p>Только известные наблюдения; неизвестное не равно нулю.</p></div>
<div class="card"><h2>Исходное размещение (OOB)</h2><select id="oobKey"><option value="">Выберите явный источник</option></select><div class="row"><button id="oobLoad">Показать</button><button id="oobPrev">‹</button><button id="oobNext">›</button><button id="oobHide">Скрыть</button></div><div id="oobInfo" class="source"></div><ol id="oobRows"></ol><p>Квадраты — проверенные исходные декларации размещения, не активные армии и не текущие позиции.</p></div>
<div class="card"><h2>Сценарный маркер OOB</h2><dl id="markerFacts"><dt>Выберите точную запись размещения выше</dt></dl><div class="row"><label>Часов на ребро <input id="markerHours" type="number" min="1" max="720" value="6"></label></div><div class="row"><button id="markerRoute" disabled>Маршрут к выбранной провинции</button><button id="markerCancel" disabled>Отменить маршрут</button><button id="markerClear" disabled>Освободить маркер</button></div><button id="markerNeeds" disabled>Исходные требования шаблона</button><dl id="markerRequirements"></dl><p>Фиолетовый маркер — отдельная сценарная проекция точной исходной записи. Позиция изменяется только по явной длительности и часам карты. Не армия, не фактическое движение, не владение и не бой.</p></div>
<div class="card"><h2>Национальный фокус</h2><div class="row"><input id="focusQuery" type="text" maxlength="128" placeholder="Часть точного ID"><button id="focusSearch">Найти</button></div><select id="focusCandidates"><option value="">Выберите точный ID</option></select><div id="focusSource" class="source"></div><dl id="focusChecks"></dl><div id="focusFacts"></div><div class="row"><label>Полит. очки <input id="focusPP" type="number" min="-500" max="2000" step="0.001"></label><button id="observePP">Записать факт</button></div><div class="row"><label>Всего ячеек <input id="focusSlots" type="number" min="0" max="4294967295"></label><button id="observeSlots">Записать факт</button></div><label><input type="checkbox" id="focusConfirm"> Явно подтверждаю нормальное завершение: выбор дерева и времени сделан мной.</label><div class="row"><button id="focusComplete" disabled>Применить завершение</button></div><div id="focusReceipt" class="source"></div><p>Не запуск фокуса: длительность, стоимость и выбор дерева не моделируются. Неизвестная проверка блокирует применение. Ввод фактов — мои наблюдения, а не данные игры.</p></div>
<div class="card"><h2>Выбранное событие</h2><label>Префикс точного ID<input id="eventQuery" type="text" maxlength="128" placeholder="Например, demo"></label><div class="row"><label>Час вызова <input id="eventScheduled" type="number" min="0" max="1000000000"></label><button id="eventSearch">Найти</button></div><select id="eventCandidates"><option value="">Выберите точный вызов</option></select><dl id="eventDetails"></dl><div class="row"><label>Вариант <select id="eventOption"><option value="">Выберите</option></select></label></div><label><input id="eventConfirm" type="checkbox"> Явно подтверждаю вызов и этот вариант на указанном часу.</label><div class="row"><button id="eventProject" disabled>Применить событие</button></div><div id="eventReceipt" class="source"></div><p>Только точные детерминированные вызовы. Нужен текущий час карты, равный ожидаемому часу. Нет автоматического запуска, случайных задержек и выбора варианта; неизвестные проверки блокируют.</p></div>
<div class="card"><h2>Отдельный сценарий производства</h2><label>Точный ID оборудования<input id="prodEquip" type="text" maxlength="128" placeholder="ID варианта"></label><div class="row"><label>Нач. час <input id="prodStart" type="number" min="0" max="1000000000"></label><label>Запас <input id="prodStock" type="number" min="0" max="1000000000"></label></div><div class="row"><label>Бюджет (тыс. долей) <input id="prodBudget" type="number" min="0" max="1000000000"></label><button id="prodBegin">Подтвердить начало</button></div><dl id="prodStatus"></dl><div class="row"><label>Конечный час <input id="prodEnd" type="number" min="0" max="1000000000"></label><label>Кредит <input id="prodCredit" type="number" min="0" max="1000000000"></label></div><div class="row"><button id="prodAdvance">Подтвердить кредит</button><button id="prodReset">Подтвердить сброс</button></div><div id="prodReceipt" class="source"></div><p>Сырой объявленный IC cost, не игровая эффективная стоимость. Ввод бюджета, кредита и часов явный, без автогенерации. Запас сценария независим от состояния страны и часов карты.</p></div>
<div class="card"><h2>Провинция</h2><dl id="province"><dt>Кликните на карту</dt></dl><div class="row"><button id="start">Старт здесь</button><button id="end">Финиш здесь</button></div></div>
<div class="card"><h2>Статический маршрут</h2><div id="endpoints">Старт: — · Финиш: —</div><div class="row"><label>Часов на ребро <input id="hours" type="number" min="1" max="720" value="6"></label></div><div class="row"><button id="route">Построить</button><button id="clear">Очистить</button></div><dl id="routeFacts"></dl><p>Линия — связи растровых провинций без явно объявленных непроходимых пар, маркер — последний достигнутый узел. Не движение армии, не проверка границ, войны или проходимости.</p></div>
<div class="card"><h2>Явное время</h2><div class="row"><button id="h1">+1 час</button><button id="h24">+24 часа</button></div><p>Только часы и прибытия выбранного маршрута. ИИ, экономика и боевые действия здесь не запускаются.</p><div id="msg" class="error" role="status"></div></div></aside></main>
<script>
'use strict';
const $=id=>document.getElementById(id);let selected=null,from=null,to=null,zoom=1,route=null,busy=false,currentTag=null,oobPage=null,focusDetails=null,eventSelected=null,marker=null;
function fields(el,items){el.replaceChildren();for(const [key,val] of items){const d=document.createElement('dt'),v=document.createElement('dd');d.textContent=key;v.textContent=val??'Неизвестно';el.append(d,v)}}
async function api(path,data){const opts=data===undefined?{}:{method:'POST',headers:{'Content-Type':'application/x-www-form-urlencoded'},body:new URLSearchParams(data).toString()};const r=await fetch(path,opts),j=await r.json();if(!r.ok)throw Error(j.error||'Ошибка сервера');return j}
function draw(){const c=$('overlay'),m=$('map');if(!m.naturalWidth)return;c.width=m.naturalWidth;c.height=m.naturalHeight;const g=c.getContext('2d');const mark=(point,color,size)=>{if(!point)return;g.fillStyle=color;g.strokeStyle='#10171b';g.lineWidth=6;g.beginPath();g.arc(point[0],point[1],size,0,Math.PI*2);g.fill();g.stroke()};if(oobPage){g.strokeStyle='#65dfde';g.lineWidth=5;for(const r of oobPage.rows){if(r.point){g.strokeRect(r.point[0]-10,r.point[1]-10,20,20)}}}if(route){g.lineWidth=7;g.strokeStyle='#f5cf7a';g.beginPath();let prev=false;for(const p of route.points){if(!p){prev=false;continue}if(prev)g.lineTo(...p);else g.moveTo(...p);prev=true}g.stroke();mark(route.points[route.provinces.indexOf(route.last_arrived)],'#ffffff',17)}mark(from?.center,'#8ee49e',12);mark(to?.center,'#f79a8c',12);mark(selected?.center,'#78cdf6',9);mark(marker?.point,'#d7a2ff',19)}
function size(){ $('mapBox').style.width=100*zoom+'%'; }
function endpoints(){ $('endpoints').textContent='Старт: '+(from?.id??'—')+' · Финиш: '+(to?.id??'—');draw()}
function show(s){$('clock').textContent=s.label+' · h'+s.clock;route=s.route;marker=s.marker??null;showMarker();fields($('routeFacts'),route?[['Провинций',route.provinces.length],['Достигнута',route.last_arrived],['Следующее прибытие',route.next_arrival??'—'],['Маршрут',route.complete?'Завершён':'В пути']]:[['Маршрут','Не выбран']]);draw()}
async function action(fn){if(busy)return;busy=true;$('msg').textContent='';try{await fn()}catch(e){$('msg').textContent=e.message}finally{busy=false}}
$('zin').onclick=()=>{zoom=Math.min(8,zoom*1.5);size()};$('zout').onclick=()=>{zoom=Math.max(1,zoom/1.5);size()};$('fit').onclick=()=>{zoom=1;size()};
$('map').onload=()=>{ $('dimensions').textContent=$('map').naturalWidth+' × '+$('map').naturalHeight;draw() };
$('map').onclick=e=>action(async()=>{const r=$('map').getBoundingClientRect(),x=Math.floor((e.clientX-r.left)*$('map').naturalWidth/r.width),y=Math.floor((e.clientY-r.top)*$('map').naturalHeight/r.height);selected=await api('/api/inspect?x='+x+'&y='+y);fields($('province'),[['ID',selected.id],['Тип',selected.kind],['Местность',selected.terrain],['Область',selected.state_name],['ID области',selected.state_id],['Владелец',selected.owner],['Категория области',selected.category],['Население области',selected.state_manpower],['Пикселей',selected.pixels]]);draw()});
$('country').onchange=()=>action(async()=>{if(!$('country').value){currentTag=null;oobPage=null;showMarker();draw();return}const c=await api('/api/country',{tag:$('country').value});currentTag=c.tag;fields($('countryFacts'),[['Тег',c.tag],['Правительство',c.government],['Стабильность',c.stability],['Поддержка войны',c.war_support],['Полит. очки',c.political_power],['Людские ресурсы',c.manpower],['Исследовательских ячеек (всего)',c.research_slots],['Областей во владении',c.states]]);await resetCountry();show(await api("/api/status"))});
const qs=values=>new URLSearchParams(values).toString();
const tag=()=>{if(!currentTag)throw Error('Сначала выберите страну');return currentTag};
async function refreshEconomy(){const e=await api('/api/economy?'+qs({tag:tag()}));fields($('economyFacts'),[['Людские ресурсы',e.manpower],['Всего фабрик',e.total_factories],['Гражданские',e.civilian_factories],['Военные',e.military_factories],['Верфи',e.naval_factories],['Исслед. ячеек',e.research_slots],['Дивизии (наблюдение)',e.divisions],['Топливо',e.fuel],['Доля топлива',e.fuel_ratio]])}
function emptySelect(el,label){el.replaceChildren();const o=document.createElement('option');o.value='';o.textContent=label;el.append(o)}
function clearFocus(){focusDetails=null;$('focusConfirm').checked=false;$('focusComplete').disabled=true;$('focusChecks').replaceChildren();$('focusFacts').replaceChildren();$('focusSource').textContent='';$('focusPP').value='';$('focusSlots').value=''}
async function resetCountry(){
    oobPage=null;draw();$('oobInfo').textContent='';$('oobRows').replaceChildren();emptySelect($('oobKey'),'Выберите явный источник');
    clearFocus();emptySelect($('focusCandidates'),'Выберите точный ID');$('focusQuery').value=tag();$('focusReceipt').textContent='';
    clearEvent();emptySelect($("eventCandidates"),"Выберите точный вызов");$("eventQuery").value="";$("eventScheduled").value="";await refreshEconomy();const keys=(await api('/api/oob-keys?'+qs({tag:tag()}))).keys;
    for(const k of keys){const o=document.createElement('option');o.value=k.key;o.dataset.command=k.command;o.textContent=k.command+' → '+k.key;$('oobKey').append(o)}
    if(!keys.length)$('oobInfo').textContent='Нет однозначного исходного OOB. Не считаем это нулём дивизий.';
}
async function showOob(offset){
    const option=$('oobKey').selectedOptions[0];if(!option?.value)throw Error('Выберите точный источник размещения');
    const d=await api('/api/oob?'+qs({tag:tag(),command:option.dataset.command,key:option.value,offset,limit:128}));
    oobPage=d;$('oobInfo').textContent=d.source+' · '+d.key+' · '+d.total+' проверено, '+d.unresolved+' не разрешено. '+(d.total?d.offset+1:0)+'–'+(d.offset+d.rows.length);
    $('oobRows').replaceChildren();for(const r of d.rows){const li=document.createElement('li');li.textContent='Пров. '+r.province+' · '+(r.name??'Без имени')+' / '+(r.template??'Шаблон неизвестен')+' ['+r.entry.join('.')+']';const b=document.createElement('button');b.type='button';b.textContent='Выбрать маркер';b.onclick=()=>action(async()=>{if(!window.confirm('Создать отдельный сценарный маркер из точной записи '+r.entry.join('.')+'?'))return;show(await api('/api/marker-bind',{tag:tag(),command:d.command,key:d.key,entry:r.entry.join('.'),confirmed:'yes'}));$('markerRequirements').replaceChildren()});li.append(' ',b);$('oobRows').append(li)}draw();
}
$('oobLoad').onclick=()=>action(()=>showOob(0));
$('oobPrev').onclick=()=>action(()=>showOob(Math.max(0,(oobPage?.offset??0)-128)));
$('oobNext').onclick=()=>action(async()=>{if(oobPage&&oobPage.offset+oobPage.rows.length<oobPage.total)await showOob(oobPage.offset+128)});
$('oobHide').onclick=()=>{oobPage=null;$('oobInfo').textContent='';$('oobRows').replaceChildren();draw()};
$('focusSearch').onclick=()=>action(async()=>{const query=$('focusQuery').value.trim()||tag();const d=await api('/api/focus-list?'+qs({tag:tag(),query,limit:128}));emptySelect($('focusCandidates'),'Выберите точный ID');for(const c of d.candidates){const o=document.createElement('option');o.value=c.id;o.textContent=c.id+' · '+(c.tree??'дерево неизвестно');$('focusCandidates').append(o)}clearFocus();$('focusReceipt').textContent=d.candidates.length+' кандидатов (макс.128; не проверка доступности)'});
function getFocusId(){if(!focusDetails)throw Error('Выберите точный ID фокуса');return focusDetails.candidate.id}
function showFocus(d){
    focusDetails=d;const c=d.candidate;$('focusSource').textContent=c.source+' · ['+c.entry.join('.')+'] · '+(c.tree??'неизвестное дерево')+' · объявленная стоимость: '+(c.cost??'неизвестна');
    fields($('focusChecks'),[['Завершён',d.completion],['Предпосылки',d.prerequisite_gate],['Взаим. исключение',d.exclusive_gate],['Доступность',d.available_gate],['Представленные проверки',d.eligibility],['Группы предпосылок',JSON.stringify(d.prerequisites)],['Группы исключения',JSON.stringify(d.exclusive)]]);
    $('focusFacts').replaceChildren();for(const f of d.observations){const row=document.createElement('label');row.textContent=f.id+' — '+(f.completed===null?'неизвестно':f.completed?'да':'нет');if(f.completed===null){const sel=document.createElement('select');for(const [v,t] of [['','Наблюдение…'],['yes','Да'],['no','Нет']]){const o=document.createElement('option');o.value=v;o.textContent=t;sel.append(o)}sel.onchange=()=>action(async()=>{if(!sel.value)return;if(!window.confirm('Записать явно наблюдаемый факт '+f.id+' = '+sel.value+'?')){sel.value='';return}showFocus(await api('/api/focus-observe',{tag:tag(),id:getFocusId(),kind:'focus',fact:f.id,value:sel.value,confirmed:'yes'}))});row.append(sel)}$('focusFacts').append(row)}
    $('focusPP').value=d.political_power??'';$('focusSlots').value=d.research_slots??'';$('focusConfirm').checked=false;$('focusComplete').disabled=true;
}
$('focusCandidates').onchange=()=>action(async()=>{if(!$('focusCandidates').value){clearFocus();return}showFocus(await api('/api/focus?'+qs({tag:tag(),id:$('focusCandidates').value})))});
for(const [button,input,kind] of [['observePP','focusPP','power'],['observeSlots','focusSlots','slots']])$(button).onclick=()=>action(async()=>{const value=$(input).value;if(!value)throw Error('Введите явное наблюдаемое значение');if(!window.confirm('Подтвердить наблюдаемое значение '+value+'?'))return;showFocus(await api('/api/focus-observe',{tag:tag(),id:getFocusId(),kind,fact:kind,value,confirmed:'yes'}));await refreshEconomy()});
$('focusConfirm').onchange=()=>{$('focusComplete').disabled=!focusDetails||!$('focusConfirm').checked};
$('focusComplete').onclick=()=>action(async()=>{if(!$('focusConfirm').checked)throw Error('Требуется явное подтверждение');const r=await api('/api/focus-complete',{tag:tag(),id:getFocusId(),confirmed:'yes'});showFocus(r.details);$('focusReceipt').textContent=r.id+' · применено эффектов '+r.applied+' · ветвей '+r.branches+' · время не изменено';await refreshEconomy()});
function clearEvent(){eventSelected=null;$('eventDetails').replaceChildren();emptySelect($('eventOption'),'Выберите вариант');$('eventConfirm').checked=false;$('eventProject').disabled=true;$('eventReceipt').textContent=''}
$('eventSearch').onclick=()=>action(async()=>{const query=$('eventQuery').value.trim(),scheduled=$('eventScheduled').value;if(!query||!scheduled)throw Error('Введите префикс ID и явный час вызова');const d=await api('/api/event-list?'+qs({tag:tag(),query,scheduled,limit:64}));clearEvent();emptySelect($('eventCandidates'),'Выберите точный вызов');for(const c of d.candidates){const o=document.createElement('option');o.value=c.index;o.dataset.scheduled=c.scheduled;o.textContent='#'+c.index+' '+c.id+' → h'+c.due;$('eventCandidates').append(o)}$('eventReceipt').textContent=d.candidates.length+' кандидатов, проверено '+d.examined+(d.truncated?' (ограниченная выдача)':'')});
$('eventCandidates').onchange=()=>action(async()=>{clearEvent();const o=$('eventCandidates').selectedOptions[0];if(!o?.value)return;const d=await api('/api/event?'+qs({tag:tag(),index:o.value,scheduled:o.dataset.scheduled}));eventSelected=d;fields($('eventDetails'),[['ID',d.id],['Вызов',d.call_path+' ['+d.call_entry.join('.')+']'],['Определение',d.event_path+' ['+d.event_entry.join('.')+']'],['Час вызова',d.scheduled],['Час исполнения',d.due_label+' · h'+d.due],['Число вариантов',d.options]]);if(d.options>128)throw Error('Слишком много вариантов');const choices=d.options?Array.from({length:d.options},(_,i)=>[String(i),'Вариант #'+i]):[['none','Без варианта']];for(const [v,t] of choices){const op=document.createElement('option');op.value=v;op.textContent=t;$('eventOption').append(op)}});
function enableEvent(){$('eventProject').disabled=!eventSelected||!$('eventOption').value||!$('eventConfirm').checked}
$('eventConfirm').onchange=enableEvent;$('eventOption').onchange=enableEvent;
$('eventProject').onclick=()=>action(async()=>{if(!eventSelected||!$('eventConfirm').checked||!$('eventOption').value)throw Error('Явное подтверждение и вариант обязательны');const r=await api('/api/event-project',{tag:tag(),index:eventSelected.index,scheduled:eventSelected.scheduled,option:$('eventOption').value,confirmed:'yes'});$('eventReceipt').textContent=r.id+' · применено '+r.applied+' эффектов, '+r.branches+' ветвей, h'+r.due;$('eventConfirm').checked=false;enableEvent();await refreshEconomy()});
function showProduction(d){const s=d.scenario;fields($('prodStatus'),s?[['Страна (закреплена)',s.country],['Вариант',s.equipment],['Архетип',s.archetype],['Источник',s.source],['Сырая стоимость',s.raw_cost],['Стоимость в тысячных',s.unit_cost_milli],['Час сценария',s.hour],['Запас сценария',s.stock],['Произведено',s.completed],['Остаток кредита',s.residual_milli],['Бюджет ост.',s.remaining_budget_milli]]:[['Сценарий','Не создан']]);$('prodBegin').disabled=!!s;$('prodAdvance').disabled=!s;$('prodReset').disabled=!s}
async function refreshProduction(){showProduction(await api('/api/production'))}
$('prodBegin').onclick=()=>action(async()=>{const equipment=$('prodEquip').value.trim(),start=$('prodStart').value,stock=$('prodStock').value,budget_milli=$('prodBudget').value;if(!equipment||!start||!stock||!budget_milli)throw Error('Все исходные наблюдения обязательны');const country=tag();if(!window.confirm('Создать независимый сценарий '+country+' / '+equipment+' с указанными наблюдениями?'))return;showProduction(await api('/api/production-start',{tag:country,equipment,start,stock,budget_milli,confirmed:'yes'}))});
$('prodAdvance').onclick=()=>action(async()=>{const end=$('prodEnd').value,credit_milli=$('prodCredit').value;if(!end||!credit_milli)throw Error('Введите конечный час и явный кредит');if(!window.confirm('Применить явно указанный кредит к закреплённому сценарию?'))return;const r=await api('/api/production-advance',{end,credit_milli,confirmed:'yes'});showProduction(r.status);$('prodReceipt').textContent='Кредит '+r.receipt.credit_milli+' · произведено '+r.receipt.completed+' · запас '+r.receipt.stock_before+' → '+r.receipt.stock_after});
$('prodReset').onclick=()=>action(async()=>{if(!window.confirm('Явно удалить только независимый сценарий производства?'))return;showProduction(await api('/api/production-reset',{confirmed:'yes'}));$('prodReceipt').textContent='Сценарий сброшен; карта не изменена'});
function showMarker(){
    fields($('markerFacts'),marker?[['Исходная страна',marker.country],['Источник',marker.source],['Ключ',marker.key],['Запись',marker.entry.join('.')],['Шаблон',marker.template_entry.join('.')],['Исходная провинция',marker.original_province],['Сценарная позиция',marker.current_province],['Выбран в час',marker.bound_at],['Маршрут',marker.route?(marker.route.complete?'Завершён':'Ожидает прибытия'):'Не выбран']]:[['Маркер','Не выбран']]);
    for(const id of ['start','route','clear'])$(id).disabled=!!marker;
    const can=!!marker&&marker.country===currentTag;
    $('markerRoute').disabled=!can;$('markerCancel').disabled=!can||!marker.route;$('markerClear').disabled=!can;$('markerNeeds').disabled=!marker;
    if(!marker)$('markerRequirements').replaceChildren();
}
$('markerRoute').onclick=()=>action(async()=>{if(!marker||!selected)throw Error('Выберите провинцию на карте');const hours=$('markerHours').value;if(!hours)throw Error('Введите явную длительность');if(!window.confirm('Маршрут сценарного маркера из '+marker.current_province+' в '+selected.id+'?'))return;show(await api('/api/marker-route',{to:selected.id,hours,confirmed:'yes'}))});
$('markerCancel').onclick=()=>action(async()=>{if(!window.confirm('Отменить только маршрут, оставив последнюю достигнутую позицию?'))return;show(await api('/api/marker-cancel',{confirmed:'yes'}))});
$('markerClear').onclick=()=>action(async()=>{if(!window.confirm('Освободить только сценарный маркер и его маршрут?'))return;show(await api('/api/marker-clear',{confirmed:'yes'}))});
$('markerNeeds').onclick=()=>action(async()=>{const r=await api('/api/marker-requirements');fields($('markerRequirements'),[['Исходный шаблон',r.template_entry.join('.')],['Объявленные людские ресурсы',r.declared_manpower],['Объявленные типы оборудования',r.declared_need===null?null:JSON.stringify(r.declared_need)],['Слотов',r.slots.length],['Неопределённости шаблона',r.issues],['Примечание','Только сырой шаблон, без численности, запаса, модификаторов или эффективного оснащения']])});
$('start').onclick=()=>{if(selected){from=selected;endpoints()}};$('end').onclick=()=>{if(selected){to=selected;endpoints()}};
$('route').onclick=()=>action(async()=>{if(!from||!to)throw Error('Выберите старт и финиш');show(await api('/api/route',{from:from.id,to:to.id,hours:$('hours').value}))});
$('clear').onclick=()=>action(async()=>{show(await api('/api/clear',{}));from=null;to=null;endpoints()});
for(const [id,h] of [['h1',1],['h24',24]])$(id).onclick=()=>action(async()=>show(await api('/api/advance',{hours:h})));
action(async()=>{for(const tag of (await api('/api/countries')).tags){const o=document.createElement('option');o.value=tag;o.textContent=tag;$('country').append(o)}show(await api('/api/status'));await refreshProduction();});
</script></body></html>"#;

/// Same local frontend, but clearly separate authored synthetic fixture from original data.
pub fn page_html(demo: bool) -> String {
    if !demo {
        return PAGE.to_owned();
    }
    PAGE.replace("HOI4 // RUST MAP LAB", "DEMO // RUST MAP LAB")
        .replace("HOI4 · Rust map lab", "DEMO · Rust map lab")
        .replace(r#"max="720" value="6""#, r#"max="720" value="2""#)
        .replace(
            "Оригинальные данные · локальный прототип · не игровая симуляция",
            "DEMO · полностью синтетические данные AAA/BBB · не HOI4",
        )
        .replace(
            "Политическая карта из установленной игры",
            "Синтетическая карта AAA/BBB (без файлов игры)",
        )
        .replace(
            "Исторические владельцы и доступные факты. Не текущая кампания.",
            "Синтетические владельцы и факты. Не история и не кампания.",
        )
        .replace(
            "Только известные исходные наблюдения",
            "Только явно заданные синтетические наблюдения",
        )
        .replace(
            "Исходное размещение (OOB)",
            "Синтетическое размещение (OOB)",
        )
        .replace("Национальный фокус", "Синтетический фокус")
        .replace("Выбранное событие", "Синтетическое событие")
        .replace(
            "Отдельный сценарий производства",
            "Синтетическое производство",
        )
        .replace(
            "исходные декларации размещения",
            "авторские синтетические декларации размещения",
        )
}

#[derive(Debug)]
pub enum Launch {
    Demo { port: u16 },
    Original { root: PathBuf, port: u16 },
}
impl Launch {
    pub fn is_demo(&self) -> bool {
        matches!(self, Self::Demo { .. })
    }
    fn port(&self) -> u16 {
        match self {
            Self::Demo { port } | Self::Original { port, .. } => *port,
        }
    }
}
pub fn parse_launch(args: &[std::ffi::OsString]) -> Result<Launch, String> {
    if args.len() != 2 {
        return Err(
            "usage: interactive_map INSTALLATION_ROOT PORT | --demo PORT (loopback only)".into(),
        );
    }
    let port = decimal::<u16>(args[1].to_str().ok_or("invalid port")?)?;
    if port < 1024 {
        return Err("choose a port 1024..=65535".into());
    }
    if args[0] == "--demo" {
        return Ok(Launch::Demo { port });
    }
    if args[0].is_empty() || args[0].to_string_lossy().starts_with("--") {
        return Err("unknown launch mode".into());
    }
    Ok(Launch::Original {
        root: PathBuf::from(&args[0]),
        port,
    })
}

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

pub fn exact_power(s: &str) -> Result<f64, String> {
    let magnitude = s.strip_prefix('-').unwrap_or(s);
    let (whole, frac) = magnitude.split_once('.').unwrap_or((magnitude, ""));
    if whole.is_empty()
        || whole.len() > 4
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || frac.len() > 3
        || !frac.bytes().all(|b| b.is_ascii_digit())
        || (magnitude.contains('.') && frac.is_empty())
    {
        return Err("expected signed decimal with at most three fractional digits".into());
    }
    let val = s.parse::<f64>().map_err(|_| "invalid power")?;
    if !(-500.0..=2000.0).contains(&val) {
        return Err("power out of range".into());
    }
    Ok(val)
}
pub fn literal_id(s: &str) -> Result<&str, String> {
    if s.is_empty()
        || s.len() > 128
        || !s.as_bytes()[0].is_ascii_alphanumeric()
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        || s.contains("..")
    {
        return Err("expected bounded literal identifier".into());
    }
    Ok(s)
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
                || (literal_id(value).is_err() && !(key == "value" && exact_power(value).is_ok()))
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
        "/" | "/map.bmp"
            | "/api/countries"
            | "/api/status"
            | "/api/inspect"
            | "/api/oob-keys"
            | "/api/oob"
            | "/api/focus-list"
            | "/api/focus"
            | "/api/economy"
            | "/api/event-list"
            | "/api/event"
    );
    let get = get
        || matches!(
            path,
            "/api/production" | "/api/marker" | "/api/marker-requirements"
        );
    let post = matches!(
        path,
        "/api/country"
            | "/api/route"
            | "/api/clear"
            | "/api/advance"
            | "/api/focus-observe"
            | "/api/focus-complete"
            | "/api/event-project"
            | "/api/production-start"
            | "/api/production-advance"
            | "/api/production-reset"
            | "/api/marker-bind"
            | "/api/marker-route"
            | "/api/marker-cancel"
            | "/api/marker-clear"
    );
    if !((method == "GET" && get) || (method == "POST" && post))
        || (!matches!(
            path,
            "/api/inspect"
                | "/api/oob-keys"
                | "/api/oob"
                | "/api/focus-list"
                | "/api/focus"
                | "/api/economy"
                | "/api/event-list"
                | "/api/event"
        ) && uri.contains('?'))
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
pub fn entry_path(raw: &str) -> Result<Vec<usize>, String> {
    let mut path = Vec::new();
    if raw.len() > 128 {
        return Err("entry path too long".into());
    }
    for s in raw.split('.') {
        if path.len() == 64 || (s.len() > 1 && s.starts_with('0')) {
            return Err("noncanonical or excessive entry path".into());
        }
        path.push(scenario_number(s)? as usize);
    }
    Ok(path)
}
fn marker_json(session: &OriginalMapSession) -> String {
    let Some(m) = session.scenario_marker() else {
        return "null".into();
    };
    format!(
        r#"{{"country":{},"command":{},"key":{},"source":{},"entry":{:?},"template_entry":{:?},"original_province":{},"current_province":{},"point":{},"bound_at":{},"route":{}}}"#,
        json_string(&m.country),
        json_string(m.command.key()),
        json_string(&m.oob_key),
        json_string(&m.source_path.to_string_lossy()),
        m.declaration_path,
        m.template_path,
        m.original_province,
        m.current_province,
        point(m.hit_pixel),
        m.bound_at.0,
        m.route.map(route_json).unwrap_or("null".into())
    )
}
fn status(session: &OriginalMapSession) -> String {
    let s = session.status();
    let l = s.label;
    format!(
        r#"{{"clock":{},"label":{},"route":{},"marker":{}}}"#,
        s.clock.0,
        json_string(&format!(
            "{}.{:02}.{:02} {:02}:00",
            l.date.year, l.date.month, l.date.day, l.hour
        )),
        s.route.map(route_json).unwrap_or("null".into()),
        marker_json(session)
    )
}
fn selected_tag(session: &OriginalMapSession, tag: &str) -> Result<(), String> {
    if session.status().selected_country.as_deref() != Some(tag) {
        return Err("country must be explicitly selected and match current session".into());
    }
    Ok(())
}
fn page_size(raw: &str) -> Result<usize, String> {
    let n = decimal(raw)?;
    if !(1..=MAX_PAGE).contains(&n) {
        return Err("page size must be 1..=128".into());
    }
    Ok(n)
}
fn oob_command(raw: &str) -> Result<OobCommand, String> {
    match raw {
        "oob" => Ok(OobCommand::Oob),
        "set_oob" => Ok(OobCommand::SetOob),
        "set_air_oob" => Ok(OobCommand::SetAirOob),
        "set_naval_oob" => Ok(OobCommand::SetNavalOob),
        _ => Err("unknown OOB command".into()),
    }
}
fn confirmed(raw: &str) -> Result<Truth, String> {
    if raw == "yes" {
        Ok(Truth::True)
    } else {
        Err("explicit confirmed=yes required".into())
    }
}
fn truth(v: Truth) -> &'static str {
    match v {
        Truth::True => "true",
        Truth::False => "false",
        Truth::Unknown => "unknown",
    }
}
fn groups(v: &[Vec<String>]) -> String {
    let json = v
        .iter()
        .map(|g| {
            format!(
                "[{}]",
                g.iter()
                    .map(|s| json_string(s))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("[{json}]")
}
fn focus_candidate(c: &FocusCandidate) -> String {
    let s = &c.selection;
    format!(
        r#"{{"id":{},"tree":{},"cost":{},"source":{},"entry":{:?}}}"#,
        json_string(&s.id),
        opt_text(c.tree_id.as_deref()),
        opt_text(c.cost.as_deref()),
        json_string(&s.source_path.to_string_lossy()),
        s.entry_path
    )
}
fn focus_details(d: &FocusDetails) -> String {
    let observations = d
        .observations
        .iter()
        .map(|f| {
            format!(
                r#"{{"id":{},"completed":{}}}"#,
                json_string(&f.id),
                opt_num(f.completed)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"candidate":{},"prerequisites":{},"exclusive":{},"observations":[{}],"completion":"{}","prerequisite_gate":"{}","exclusive_gate":"{}","available_gate":"{}","eligibility":"{}","political_power":{},"research_slots":{}}}"#,
        focus_candidate(&d.candidate),
        groups(&d.prerequisite_groups),
        groups(&d.exclusive_groups),
        observations,
        truth(d.completion),
        truth(d.checks.prerequisites),
        truth(d.checks.exclusive_clear),
        truth(d.checks.available),
        truth(d.represented_eligibility),
        opt_num(d.political_power.filter(|p| p.is_finite())),
        opt_num(d.research_slots)
    )
}
pub fn scenario_number(s: &str) -> Result<u64, String> {
    let n = decimal::<u64>(s)?;
    if n > 1_000_000_000 {
        return Err("scenario number exceeds 1e9".into());
    }
    Ok(n)
}
pub fn event_option(s: &str) -> Result<Option<usize>, String> {
    if s == "none" {
        return Ok(None);
    }
    Ok(Some(scenario_number(s)? as usize))
}
fn event_info(
    country: &str,
    index: usize,
    id: &str,
    call_path: &std::path::Path,
    call_entry: &[usize],
    event_path: &std::path::Path,
    event_entry: &[usize],
    scheduled: u64,
    due: u64,
    label: hoi4_data_engine::scheduler::ClockLabel,
    options: usize,
) -> String {
    format!(
        r#"{{"country":{},"index":{},"id":{},"call_path":{},"call_entry":{:?},"event_path":{},"event_entry":{:?},"scheduled":{},"due":{},"due_label":{},"options":{}}}"#,
        json_string(country),
        index,
        json_string(id),
        json_string(&call_path.to_string_lossy()),
        call_entry,
        json_string(&event_path.to_string_lossy()),
        event_entry,
        scheduled,
        due,
        json_string(&format!(
            "{}.{:02}.{:02} {:02}:00",
            label.date.year, label.date.month, label.date.day, label.hour
        )),
        options
    )
}
fn event_selection(s: &hoi4_data_engine::interactive::InteractiveEventSelection) -> String {
    event_info(
        s.country(),
        s.call_index(),
        s.event_id(),
        s.call_path(),
        &s.call_source().entry_path,
        s.event_path(),
        &s.event_source().entry_path,
        s.scheduled_at().0,
        s.due().0,
        s.due_label(),
        s.option_count(),
    )
}
fn production_status(data: &Data) -> String {
    let Some(s) = data.production.as_ref().map(|p| p.status()) else {
        return r#"{"scenario":null}"#.into();
    };
    let (path, raw) = match &s.cost_basis {
        hoi4_data_engine::production::ProgressCostBasis::CatalogRawEquipment {
            source_path,
            raw_literal,
            ..
        } => (json_string(source_path), json_string(raw_literal)),
        _ => ("null".into(), "null".into()),
    };
    format!(
        r#"{{"scenario":{{"country":{},"equipment":{},"archetype":{},"source":{},"raw_cost":{},"unit_cost_milli":{},"start_hour":{},"hour":{},"initial_stock":{},"stock":{},"initial_budget_milli":{},"remaining_budget_milli":{},"completed":{},"residual_milli":{}}}}}"#,
        json_string(&s.country),
        json_string(&s.equipment),
        json_string(&s.archetype),
        path,
        raw,
        s.unit_cost_milli,
        s.start_hour,
        s.hour,
        s.initial_stock,
        s.stock,
        s.initial_budget_milli,
        s.remaining_budget_milli,
        s.completed,
        s.residual_milli
    )
}
fn dispatch(
    session: &mut OriginalMapSession,
    data: &mut Data,
    req: Request<'_>,
) -> Result<String, String> {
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
        "/api/marker" => Ok(format!(r#"{{"marker":{}}}"#, marker_json(session))),
        "/api/marker-bind" => {
            let f = parse_fields(req.body, &["tag", "command", "key", "entry", "confirmed"])?;
            selected_tag(session, f["tag"])?;
            let confirmation = confirmed(f["confirmed"])?;
            let command = oob_command(f["command"])?;
            let entry = entry_path(f["entry"])?;
            let report = project_static_oob_markers(
                &data.units,
                &data.countries,
                session.map(),
                f["tag"],
                command,
                f["key"],
                4096,
            )
            .map_err(|e| format!("{e:?}"))?;
            session.bind_scenario_marker_from_source(
                &data.units,
                &data.countries,
                f["tag"],
                command,
                f["key"],
                report.source.file_path,
                &entry,
                confirmation,
            )?;
            Ok(status(session))
        }
        "/api/marker-route" => {
            let f = parse_fields(req.body, &["to", "hours", "confirmed"])?;
            let hours = scenario_number(f["hours"])?;
            if !(1..=720).contains(&hours) {
                return Err("hours per edge must be 1..=720".into());
            }
            session.start_scenario_marker_route(
                decimal(f["to"])?,
                PathLayer::PhysicalExcludingDeclaredImpassable,
                hours,
                confirmed(f["confirmed"])?,
            )?;
            Ok(status(session))
        }
        "/api/marker-cancel" => {
            let f = parse_fields(req.body, &["confirmed"])?;
            session.cancel_scenario_marker_route(confirmed(f["confirmed"])?)?;
            Ok(status(session))
        }
        "/api/marker-clear" => {
            let f = parse_fields(req.body, &["confirmed"])?;
            session.clear_scenario_marker(confirmed(f["confirmed"])?)?;
            Ok(status(session))
        }
        "/api/marker-requirements" => {
            let m = session
                .scenario_marker()
                .ok_or("no pinned scenario marker")?;
            let row = select_static_oob_marker(
                &data.units,
                &data.countries,
                session.map(),
                &m.country,
                m.command,
                &m.oob_key,
                &m.source_path,
                &m.declaration_path,
            )
            .map_err(|e| format!("{e:?}"))?;
            let r =
                hoi4_data_engine::interactive_template::inspect_static_oob_template_requirements(
                    &data.units,
                    &row,
                )
                .map_err(|e| format!("{e:?}"))?;
            let needs = r.declared_need.as_ref().map(|map| {
                map.iter()
                    .map(|(k, v)| format!("{}:{}", json_string(k), json_string(&v.to_string())))
                    .collect::<Vec<_>>()
                    .join(",")
            });
            let slots = r
                .slots
                .iter()
                .map(|slot| {
                    format!(
                        r#"{{"group":{},"path":{:?},"token":{},"manpower":{},"issues":{}}}"#,
                        json_string(&format!("{:?}", slot.group)),
                        slot.path,
                        opt_text(slot.token),
                        slot.declared_manpower
                            .map(|v| json_string(&v.to_string()))
                            .unwrap_or("null".into()),
                        slot.issues.len()
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            Ok(format!(
                r#"{{"template_entry":{:?},"declared_manpower":{},"declared_need":{},"issues":{},"slots":[{}]}}"#,
                r.template_path,
                r.declared_manpower
                    .map(|v| json_string(&v.to_string()))
                    .unwrap_or("null".into()),
                needs.map(|s| format!("{{{s}}}")).unwrap_or("null".into()),
                r.issues.len(),
                slots
            ))
        }
        "/api/event-list" => {
            let f = parse_fields(req.query, &["tag", "query", "scheduled", "limit"])?;
            selected_tag(session, f["tag"])?;
            let p = session
                .list_event_candidates(
                    &data.focus_catalog,
                    f["query"],
                    hoi4_data_engine::scheduler::GameHour(scenario_number(f["scheduled"])?),
                    page_size(f["limit"])?,
                )
                .map_err(|e| format!("{e:?}"))?;
            let rows = p
                .candidates
                .iter()
                .map(|c| {
                    event_info(
                        &c.country,
                        c.call_index,
                        &c.event_id,
                        &c.call_path,
                        &c.call_source.entry_path,
                        &c.event_path,
                        &c.event_source.entry_path,
                        c.scheduled_at.0,
                        c.due.0,
                        c.due_label,
                        c.option_count,
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            Ok(format!(
                r#"{{"candidates":[{}],"examined":{},"truncated":{}}}"#,
                rows, p.examined, p.truncated
            ))
        }
        "/api/event" => {
            let f = parse_fields(req.query, &["tag", "index", "scheduled"])?;
            selected_tag(session, f["tag"])?;
            let e = session
                .inspect_event_call(
                    &data.focus_catalog,
                    scenario_number(f["index"])? as usize,
                    hoi4_data_engine::scheduler::GameHour(scenario_number(f["scheduled"])?),
                    None,
                )
                .map_err(|e| format!("{e:?}"))?;
            Ok(event_selection(&e))
        }
        "/api/event-project" => {
            let f = parse_fields(
                req.body,
                &["tag", "index", "scheduled", "option", "confirmed"],
            )?;
            selected_tag(session, f["tag"])?;
            let confirmation = confirmed(f["confirmed"])?;
            let option = event_option(f["option"])?;
            let e = session
                .inspect_event_call(
                    &data.focus_catalog,
                    scenario_number(f["index"])? as usize,
                    hoi4_data_engine::scheduler::GameHour(scenario_number(f["scheduled"])?),
                    None,
                )
                .map_err(|e| format!("{e:?}"))?;
            let receipt = session
                .project_confirmed_event(&data.focus_catalog, &e, option, confirmation)
                .map_err(|e| format!("{e:?}"))?;
            Ok(format!(
                r#"{{"id":{},"index":{},"due":{},"option":{},"applied":{},"branches":{}}}"#,
                json_string(&receipt.event_id),
                receipt.call_index,
                receipt.due.0,
                opt_num(receipt.option),
                receipt.applied,
                receipt.selected_branches
            ))
        }
        "/api/production" => Ok(production_status(data)),
        "/api/production-start" => {
            let f = parse_fields(
                req.body,
                &[
                    "tag",
                    "equipment",
                    "start",
                    "stock",
                    "budget_milli",
                    "confirmed",
                ],
            )?;
            selected_tag(session, f["tag"])?;
            confirmed(f["confirmed"])?;
            if data.production.is_some() {
                return Err("existing scenario: explicitly reset before replacing".into());
            }
            data.production = Some(
                hoi4_data_engine::interactive_economy::InteractiveProductionScenario::start(
                    session.world(),
                    &data.production_catalog,
                    f["tag"],
                    f["equipment"],
                    scenario_number(f["start"])?,
                    scenario_number(f["stock"])?,
                    scenario_number(f["budget_milli"])?,
                    true,
                )
                .map_err(|e| format!("{e:?}"))?,
            );
            Ok(production_status(data))
        }
        "/api/production-advance" => {
            let f = parse_fields(req.body, &["end", "credit_milli", "confirmed"])?;
            confirmed(f["confirmed"])?;
            let scenario = data
                .production
                .as_mut()
                .ok_or("no explicit production scenario")?;
            let r = scenario
                .advance(
                    scenario_number(f["end"])?,
                    scenario_number(f["credit_milli"])?,
                    true,
                )
                .map_err(|e| format!("{e:?}"))?;
            Ok(format!(
                r#"{{"receipt":{{"start":{},"end":{},"credit_milli":{},"completed":{},"stock_before":{},"stock_after":{},"residual_milli":{},"remaining_budget_milli":{}}},"status":{}}}"#,
                r.credit.start_hour,
                r.credit.end_hour,
                r.credit.credit_milli,
                r.credit.completed_in_slice,
                r.stock.before,
                r.stock.after,
                r.credit.residual_milli,
                r.remaining_budget_milli,
                production_status(data)
            ))
        }
        "/api/production-reset" => {
            let f = parse_fields(req.body, &["confirmed"])?;
            confirmed(f["confirmed"])?;
            if data.production.take().is_none() {
                return Err("no explicit production scenario".into());
            }
            Ok(production_status(data))
        }
        "/api/oob-keys" => {
            let f = parse_fields(req.query, &["tag"])?;
            let tag = f["tag"];
            selected_tag(session, tag)?;
            let c = data
                .countries
                .snapshots
                .get(tag)
                .ok_or("no exact original country snapshot")?;
            let rows = OobCommand::ALL
                .iter()
                .filter_map(|command| {
                    c.explicit.get(command.key()).map(|key| {
                        format!(
                            r#"{{"command":{},"key":{}}}"#,
                            json_string(command.key()),
                            json_string(key)
                        )
                    })
                })
                .collect::<Vec<_>>()
                .join(",");
            Ok(format!(r#"{{"keys":[{rows}]}}"#))
        }
        "/api/oob" => {
            let f = parse_fields(req.query, &["tag", "command", "key", "offset", "limit"])?;
            let tag = f["tag"];
            selected_tag(session, tag)?;
            let command = oob_command(f["command"])?;
            let offset = decimal::<usize>(f["offset"])?;
            let limit = page_size(f["limit"])?;
            let report = project_static_oob_markers(
                &data.units,
                &data.countries,
                session.map(),
                tag,
                command,
                f["key"],
                4096,
            )
            .map_err(|e| format!("{e:?}"))?;
            if offset > report.rows.len() {
                return Err("offset exceeds verified records".into());
            }
            let rows = report
                .rows
                .iter()
                .skip(offset)
                .take(limit)
                .map(|row| {
                    let hit = session.province_hit_pixel(row.province)?;
                    Ok(format!(
                        r#"{{"province":{},"point":{},"name":{},"template":{},"entry":{:?}}}"#,
                        row.province,
                        point(hit),
                        opt_text(row.declaration.name.as_deref()),
                        opt_text(row.template.name.as_deref()),
                        row.declaration.path
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?
                .join(",");
            Ok(format!(
                r#"{{"source":{},"command":{},"key":{},"total":{},"unresolved":{},"offset":{},"rows":[{}]}}"#,
                json_string(&report.source.file_path.to_string_lossy()),
                json_string(command.key()),
                json_string(report.source.oob_key),
                report.rows.len(),
                report.unresolved.len(),
                offset,
                rows
            ))
        }
        "/api/focus-list" => {
            let f = parse_fields(req.query, &["tag", "query", "limit"])?;
            selected_tag(session, f["tag"])?;
            let rows = session
                .list_focus_candidates(&data.focus_catalog, f["query"], page_size(f["limit"])?)
                .map_err(|e| format!("{e:?}"))?;
            Ok(format!(
                r#"{{"candidates":[{}]}}"#,
                rows.iter()
                    .map(focus_candidate)
                    .collect::<Vec<_>>()
                    .join(",")
            ))
        }
        "/api/focus" => {
            let f = parse_fields(req.query, &["tag", "id"])?;
            selected_tag(session, f["tag"])?;
            Ok(focus_details(
                &session
                    .inspect_focus(&data.focus_catalog, f["id"])
                    .map_err(|e| format!("{e:?}"))?,
            ))
        }
        "/api/focus-observe" => {
            let f = parse_fields(
                req.body,
                &["tag", "id", "kind", "fact", "value", "confirmed"],
            )?;
            selected_tag(session, f["tag"])?;
            let confirmation = confirmed(f["confirmed"])?;
            let selection = session
                .inspect_focus(&data.focus_catalog, f["id"])
                .map_err(|e| format!("{e:?}"))?
                .candidate
                .selection;
            let mut observations = Vec::new();
            let mut pp = None;
            let mut slots = None;
            match f["kind"] {
                "focus" => observations.push(FocusFactInput {
                    id: f["fact"].into(),
                    completed: match f["value"] {
                        "yes" => true,
                        "no" => false,
                        _ => return Err("expected yes/no".into()),
                    },
                }),
                "power" if f["fact"] == "power" => {
                    let v = exact_power(f["value"])?;
                    if !v.is_finite() || !(-500.0..=2000.0).contains(&v) {
                        return Err("power out of range".into());
                    }
                    pp = Some(v)
                }
                "slots" if f["fact"] == "slots" => slots = Some(decimal::<u32>(f["value"])?),
                _ => return Err("unknown explicit observation kind".into()),
            }
            session
                .observe_focus_inputs(
                    &data.focus_catalog,
                    &selection,
                    &observations,
                    pp,
                    slots,
                    confirmation,
                )
                .map_err(|e| format!("{e:?}"))?;
            Ok(focus_details(
                &session
                    .inspect_focus(&data.focus_catalog, f["id"])
                    .map_err(|e| format!("{e:?}"))?,
            ))
        }
        "/api/focus-complete" => {
            let f = parse_fields(req.body, &["tag", "id", "confirmed"])?;
            selected_tag(session, f["tag"])?;
            let confirmation = confirmed(f["confirmed"])?;
            let selection = session
                .inspect_focus(&data.focus_catalog, f["id"])
                .map_err(|e| format!("{e:?}"))?
                .candidate
                .selection;
            let receipt = session
                .project_confirmed_focus_completion(&data.focus_catalog, &selection, confirmation)
                .map_err(|e| format!("{e:?}"))?;
            Ok(format!(
                r#"{{"id":{},"applied":{},"branches":{},"details":{}}}"#,
                json_string(&receipt.id),
                receipt.applied,
                receipt.selected_branches,
                focus_details(
                    &session
                        .inspect_focus(&data.focus_catalog, f["id"])
                        .map_err(|e| format!("{e:?}"))?
                )
            ))
        }
        "/api/economy" => {
            let f = parse_fields(req.query, &["tag"])?;
            selected_tag(session, f["tag"])?;
            let e = hoi4_data_engine::interactive_economy::inspect_country_economy_facts(
                session.world(),
                f["tag"],
            )
            .map_err(|e| format!("{e:?}"))?;
            Ok(format!(
                r#"{{"manpower":{},"total_factories":{},"civilian_factories":{},"military_factories":{},"naval_factories":{},"research_slots":{},"divisions":{},"fuel":{},"fuel_ratio":{}}}"#,
                opt_num(e.manpower),
                opt_num(e.total_factories),
                opt_num(e.civilian_factories),
                opt_num(e.military_factories),
                opt_num(e.naval_factories),
                opt_num(e.research_slots),
                opt_num(e.divisions),
                opt_num(e.fuel),
                opt_num(e.fuel_ratio)
            ))
        }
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
            if session.scenario_marker().is_some() {
                return Err("use explicit marker cancel or release".into());
            }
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
    data: &mut Data,
    page: &[u8],
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let raw = read_request(stream)?;
    let result = parse_request(&raw, host);
    match result {
        Ok(req) if req.path == "/" => respond(stream, "200 OK", "text/html; charset=utf-8", page),
        Ok(req) if req.path == "/map.bmp" => respond(stream, "200 OK", "image/bmp", bmp),
        other => match other.and_then(|req| {
            dispatch(session, data, req).and_then(|json| {
                if json.len() > MAX_API_JSON {
                    Err("API response exceeds bound".into())
                } else {
                    Ok(json)
                }
            })
        }) {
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
                format!(
                    r#"{{"error":{}}}"#,
                    json_string(if e.len() > 8192 {
                        "request failed; diagnostic exceeded bound"
                    } else {
                        &e
                    })
                )
                .as_bytes(),
            ),
        },
    }
}
#[cfg(test)]
pub struct DemoHttpHarness {
    session: OriginalMapSession,
    data: Data,
}
#[cfg(test)]
impl DemoHttpHarness {
    pub fn new() -> Result<Self, String> {
        let fixture = hoi4_data_engine::interactive_demo::build_demo()?;
        Ok(Self {
            session: fixture.session,
            data: Data {
                countries: fixture.countries,
                units: fixture.units,
                focus_catalog: fixture.focus_catalog,
                production_catalog: fixture.production_catalog,
                production: None,
            },
        })
    }
    pub fn request(&mut self, raw: &str) -> Result<String, String> {
        let req = parse_request(raw.as_bytes(), "127.0.0.1:8766")?;
        dispatch(&mut self.session, &mut self.data, req)
    }
}
fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let launch = parse_launch(&args)?;
    let port = launch.port();
    let demo = launch.is_demo();
    let host = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&host).map_err(|e| format!("cannot bind {host}: {e}"))?;
    let (mut session, mut data) = match launch {
        Launch::Demo { .. } => {
            let fixture = hoi4_data_engine::interactive_demo::build_demo()?;
            (
                fixture.session,
                Data {
                    countries: fixture.countries,
                    units: fixture.units,
                    focus_catalog: fixture.focus_catalog,
                    production_catalog: fixture.production_catalog,
                    production: None,
                },
            )
        }
        Launch::Original { root, .. } => {
            let date = Date(1936, 1, 1);
            let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian)
                .map_err(|e| format!("{e:?}"))?;
            let session = OriginalMapSession::load(&root, date, calendar)?;
            let data = Data {
                countries: CountryDataset::load(&root, date)?,
                units: UnitsDataset::load_with_workers(&root, 6)?,
                focus_catalog: Catalog::load(&root)?,
                production_catalog: hoi4_data_engine::production::Catalog::load(&root)?,
                production: None,
            };
            (session, data)
        }
    };
    let bmp = session.render_map_bmp()?;
    let page = page_html(demo);
    println!("Local map lab: http://{host}/ (Ctrl+C to stop; no game files written)");
    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                if let Err(e) = serve(
                    &mut stream,
                    &host,
                    &mut session,
                    &bmp,
                    &mut data,
                    page.as_bytes(),
                ) {
                    eprintln!("Local request closed: {e}")
                }
            }
            Err(e) => eprintln!("Accept: {e}"),
        }
    }
    Ok(())
}
