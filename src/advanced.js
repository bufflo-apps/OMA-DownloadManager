/* OMA-DownloadManager v13 advanced/automation (frontend) */
(function(){
const $=id=>document.getElementById(id);
const msg=t=>{ const el=$('advMsg'); if(el) el.textContent=t; };
const safeJson=(key,fallback)=>{ try{ const v=JSON.parse(localStorage.getItem(key)||'null');
  return v==null?fallback:v; }catch(e){ return fallback; } };
let adv=safeJson('bdm-advanced',{}); if(typeof adv!=='object'||Array.isArray(adv)) adv={};
const fields={advProxy:'proxy',advIface:'iface',advAllowedHosts:'allowed_header_hosts',
  advPostMove:'post_move_dir',advPostName:'post_name_rule',advPostScript:'post_script',
  advWebhook:'webhook',advUpdateUrl:'update_url',advClassifyPreset:'classify_preset',advBtSelect:'bt_select_files',advCookieProfile:'cookie_profile'};
const checks={advAutoTune:'auto_tune',advHttp3:'http3',advBlockPrivate:'block_private',
  advYtAria2:'yt_external_aria2',advClassify:'classify_enabled',advSequential:'sequential',advPostExtract:'post_extract'};
function collect(){
  for(const [id,k] of Object.entries(fields)) adv[k]=$(id).value.trim();
  for(const [id,k] of Object.entries(checks)) adv[k]=$(id).checked;
  adv.seed_ratio=parseFloat($('advSeedRatio').value)||0;
  adv.bt_priority=adv.sequential?'head':'';
  adv.siteRules=$('advSiteRules').value.trim();
  adv.mirrors=$('advMirrors').value.trim();
  adv.nightSpeed=parseInt($('advNightSpeed').value)||0;
  adv.daySpeed=parseInt($('advDaySpeed').value)||0;
  adv.feedUrl=$('advFeedUrl').value.trim();
  adv.feedWatch=$('advFeedWatch').checked;
  localStorage.setItem('bdm-advanced',JSON.stringify(adv));
  invoke('set_advanced',{settings:adv}).catch(e=>msg(String(e)));
}
function apply(){
  for(const [id,k] of Object.entries(fields)) if(adv[k]!=null) $(id).value=adv[k];
  for(const [id,k] of Object.entries(checks)) if(adv[k]!=null) $(id).checked=!!adv[k];
  if(adv.seed_ratio!=null) $('advSeedRatio').value=adv.seed_ratio;
  $('advSiteRules').value=adv.siteRules||''; $('advMirrors').value=adv.mirrors||'';
  $('advNightSpeed').value=adv.nightSpeed||0; $('advDaySpeed').value=adv.daySpeed||0;
  $('advFeedUrl').value=adv.feedUrl||''; $('advFeedWatch').checked=!!adv.feedWatch;
}
document.querySelectorAll('#advancedBox input,#advancedBox select')
  .forEach(el=>el.addEventListener('change',collect));
apply(); collect();
/* site rules + duplicate URL + time-of-day speed, applied before add */
const origAddUrls=addUrls;
addUrls=async function(urls,opts){
  opts=opts||{};
  const seen=new Set(), fresh=[];
  for(const u of urls){
    if(seen.has(u)) continue; seen.add(u);
    if((lastJobs||[]).some(j=>j.url===u&&['downloading','queued','done'].includes(j.status))){
      if(!confirm('이미 있는 주소입니다. 그래도 추가할까요?\n'+u)) continue;
    }
    fresh.push(u);
  }
  if(!fresh.length) return {added:0,errors:['중복 주소 건너뜀']};
  try{
    const host=new URL(fresh[0]).hostname;
    for(const rule of (adv.siteRules||'').split(';')){
      const [h,rest]=rule.split('='); if(!rest||host!==h.trim()) continue;
      const [dir,engine,conn,speed]=rest.split('|');
      if(dir) $('dir').value=dir.trim();
      if(engine) $('engine').value=engine.trim();
      if(conn) $('connections').value=conn.trim();
      if(speed) $('speedLimit').value=speed.trim();
      msg('사이트 규칙 적용: '+host);
    }
  }catch(e){}
  applyTimeSpeed();
  return origAddUrls(fresh,opts);
};
function applyTimeSpeed(){
  const h=new Date().getHours(), night=(h>=23||h<7);
  const v=night?(adv.nightSpeed||0):(adv.daySpeed||0);
  if(adv.nightSpeed||adv.daySpeed) $('speedLimit').value=v;
}
setInterval(applyTimeSpeed,60000); applyTimeSpeed();
/* completion post-actions + mirror retry + stats */
const postDone=new Set(safeJson('bdm-postdone',[]));
const mirrorTried=new Set(safeJson('bdm-mirrortried',[]));
const jobKey=j=>[j.url,j.path,j.created_at].join('|'); // stable across restarts (job.id is regenerated on restore)
let stats=safeJson('bdm-stats',{}); if(typeof stats!=='object'||Array.isArray(stats)) stats={};
const speedSeries=[];
setInterval(async()=>{
  const jobs=await invoke('list_downloads').catch(()=>[]);
  const total=jobs.filter(j=>j.status==='downloading')
    .reduce((a,j)=>a+(j.speed_kbps||0),0);
  speedSeries.push(total); if(speedSeries.length>120) speedSeries.shift();
  drawGraph(); renderStats(jobs);
  for(const j of jobs){
    if(j.status==='done'&&!postDone.has(jobKey(j))&&!postDone.has(j.id)){
      postDone.add(jobKey(j));
      localStorage.setItem('bdm-postdone',JSON.stringify([...postDone].slice(-500)));
      const host=(()=>{try{return new URL(j.url).hostname}catch(e){return 'local'}})();
      stats[host]=stats[host]||{done:0,fail:0,bytes:0};
      stats[host].done++; stats[host].bytes+=j.done_bytes||0;
      localStorage.setItem('bdm-stats',JSON.stringify(stats));
      if(adv.classify_enabled||adv.post_extract||adv.post_move_dir||adv.post_name_rule||adv.post_script||adv.webhook){
        invoke('post_action',{path:j.path,filename:j.filename,url:j.url})
          .then(r=>msg('완료 후 작업: '+r)).catch(e=>msg(String(e)));
      }
    }
    if(j.status==='error'&&adv.mirrors&&!mirrorTried.has(jobKey(j))){
      mirrorTried.add(jobKey(j));
      localStorage.setItem('bdm-mirrortried',JSON.stringify([...mirrorTried].slice(-500)));
      const mirrors=adv.mirrors.split(/[\n,]/).map(x=>x.trim()).filter(Boolean);
      for(const m of mirrors){
        try{
          const u=new URL(j.url), mu=new URL(m);
          u.protocol=mu.protocol; u.host=mu.host;
          const r=await origAddUrls([u.toString()],{});
          if(r.added){ msg('미러로 다시 받기: '+u.host); break; }
        }catch(e){}
      }
    }
  }
},5000);
function drawGraph(){
  const cv=$('advSpeedGraph'); if(!cv) return;
  const cx=cv.getContext('2d'); cx.clearRect(0,0,cv.width,cv.height);
  if(speedSeries.length<2) return;
  const max=Math.max(...speedSeries,1);
  cx.strokeStyle='#b07d3c'; cx.lineWidth=2; cx.beginPath();
  speedSeries.forEach((v,i)=>{
    const x=i/(speedSeries.length-1)*(cv.width-4)+2;
    const y=cv.height-4-(v/max)*(cv.height-10);
    i?cx.lineTo(x,y):cx.moveTo(x,y);
  }); cx.stroke();
  cx.fillStyle='#888'; cx.fillText('속도 이력 최대 '+(max>1024?(max/1024).toFixed(1)+' MB/s':max.toFixed(0)+' KB/s'),6,12);
}
function renderStats(jobs){
  const parts=Object.entries(stats).slice(0,8).map(([h,s])=>{
    const tot=s.done+s.fail;
    return h+' 성공 '+(tot?Math.round(s.done/tot*100):100)+'% · '+(s.bytes/1048576).toFixed(1)+'MB';
  });
  $('advStats').textContent=parts.length?('서버 통계: '+parts.join(' / ')):'';
}
/* buttons */
$('advRetryFailedBtn').onclick=async()=>{
  const jobs=await invoke('list_downloads').catch(()=>[]);
  let n=0;
  for(const j of jobs.filter(j=>j.status==='error')){
    try{ await invoke('resume_download',{id:j.id,force:false}); n++; }catch(e){}
  }
  msg('실패 항목 '+n+'개 재시도');
};
$('advCheckLinksBtn').onclick=async()=>{
  const urls=$('url').value.split('\n').map(x=>x.trim()).filter(Boolean);
  if(!urls.length){ msg('검사할 주소를 입력칸에 넣으세요'); return; }
  msg('링크 검사 중…');
  const res=await invoke('check_links',{urls}).catch(e=>{msg(String(e));return[]});
  const sorted=res.slice().sort((a,b)=>
    (a.expires||'9999').localeCompare(b.expires||'9999'));
  $('url').value=sorted.filter(r=>r.ok).map(r=>r.url).join('\n');
  msg(res.map(r=>(r.ok?'✓ ':'✗ ')+r.url+' '+r.status
    +(r.expires?' 만료 '+r.expires:'')).join(' · '));
};
async function feedFetch(){
  const url=$('advFeedUrl').value.trim(); if(!url) return;
  const links=await invoke('fetch_feed_links',{url}).catch(e=>{msg(String(e));return[]});
  const seen=new Set(safeJson('bdm-feedseen',[]));
  const fresh=links.filter(u=>!seen.has(u));
  fresh.forEach(u=>seen.add(u));
  localStorage.setItem('bdm-feedseen',JSON.stringify([...seen].slice(-1000)));
  if(fresh.length){
    $('url').value=($('url').value?$('url').value+'\n':'')+fresh.join('\n');
    msg('피드 새 링크 '+fresh.length+'개 (자동 시작 안 함)');
  } else msg('피드 새 링크 없음');
}
$('advFeedBtn').onclick=feedFetch;
setInterval(()=>{ if($('advFeedWatch').checked) feedFetch(); },600000);
$('advTorrentFilesBtn').onclick=async()=>{
  const path=prompt('토렌트 파일 경로'); if(!path) return;
  const files=await invoke('torrent_files',{path}).catch(e=>{msg(String(e));return[]});
  if(files.length) msg(files.slice(0,30).join(' · ')
    +' — 받을 번호를 토렌트 파일 선택 칸에 넣으세요');
};
$('advDupHashBtn').onclick=async()=>{
  const jobs=(await invoke('list_downloads').catch(()=>[]))
    .filter(j=>j.status==='done'&&j.mode==='file'&&!j.torrent);
  const byHash={}; let checked=0;
  for(const j of jobs.slice(0,100)){
    try{ const h=await invoke('sha256_file',{path:j.path});
      (byHash[h]=byHash[h]||[]).push(j.filename); checked++;
      msg('해시 검사 '+checked+'/'+Math.min(jobs.length,100));
    }catch(e){}
  }
  const dups=Object.values(byHash).filter(v=>v.length>1);
  msg(dups.length?('같은 파일: '+dups.map(v=>v.join(' = ')).join(' / '))
    :'같은 해시 파일 없음 ('+checked+'개 검사)');
};
$('advExportBtn').onclick=()=>{
  const data={queue:safeJson('bdm-queue',[]),
    stats,advanced:adv,exportedAt:new Date().toISOString()};
  const a=document.createElement('a');
  a.href=URL.createObjectURL(new Blob([JSON.stringify(data,null,2)],
    {type:'application/json'}));
  a.download='oma-downloadmanager-history.json'; a.click();
  URL.revokeObjectURL(a.href);
};
$('advImportFile').onchange=async e=>{
  const f=e.target.files[0]; if(!f) return;
  try{
    const data=JSON.parse(await f.text());
    if(Array.isArray(data.queue)){
      localStorage.setItem('bdm-queue',JSON.stringify(data.queue));
      msg('이력 '+data.queue.length+'개 가져옴 — 재시작하면 대기열로 복원됩니다');
    }
    if(data.stats){ stats=data.stats;
      localStorage.setItem('bdm-stats',JSON.stringify(stats)); }
  }catch(err){ msg('가져오기 실패: '+err); }
};
/* 설정 복원 적용: 백엔드 파일만 바꾸면 다음 실행 때 localStorage 값이
   다시 덮어써서 복원이 무효가 됐다. 복원 내용을 localStorage와 화면,
   백엔드에 모두 바로 반영한다. */
window.__omaApplyRestoredAdvanced=(frontendText,advancedText)=>{
  let applied=false;
  try{
    if(frontendText){
      const frontend=JSON.parse(frontendText);
      for(const key of ['bdm-settings','bdm-dir','bdm-advanced','bdm-theme','bdm-lang',
                        'omasongdown-queue-height','omasongdown-queue-collapsed']){
        if(typeof frontend[key]==='string') localStorage.setItem(key,frontend[key]);
      }
      if(typeof frontend['bdm-advanced']==='string'){
        adv=JSON.parse(frontend['bdm-advanced'])||{}; applied=true;
      }
    }
    if(!applied&&advancedText){
      // 구버전 백업(frontend.json 없음): 백엔드 advanced.json을
      // localStorage 복사본 위에 병합해 다음 실행 때 되돌아가지 않게 한다.
      adv=Object.assign({},adv,JSON.parse(advancedText)||{}); applied=true;
    }
  }catch(e){ msg('복원 적용 실패: '+e); return false; }
  if(applied){ apply(); collect(); }
  if(window.__omaApplyRestoredMain) window.__omaApplyRestoredMain();
  if(window.__omaSongReloadSettings) window.__omaSongReloadSettings();
  return true;
};
})();

/* v14: 탭 분리 + 업데이트/로그/백업
   v18: msg는 첫 번째 IIFE 안에만 있어서 버튼 4개가 클릭 시
   ReferenceError로 죽고 백엔드를 부르지 못했다. 여기서 다시 정의한다. */
(function(){
  const msg=t=>{ const el=document.getElementById('advMsg');
    if(el) el.textContent=t; };
  const generalIds=['menubar','toolbar','slotbar','main','statusbar'];
  function showTab(song){
    generalIds.forEach(id=>{const el=document.getElementById(id); if(el) el.style.display=song?'none':'';});
    document.getElementById('songTab').classList.toggle('active',song);
    document.getElementById('tabGeneralBtn').classList.toggle('active',!song);
    document.getElementById('tabSongBtn').classList.toggle('active',song);
  }
  document.getElementById('tabGeneralBtn').onclick=()=>showTab(false);
  document.getElementById('tabSongBtn').onclick=()=>showTab(true);
  const on=(id,fn)=>{const el=document.getElementById(id); if(el) el.onclick=fn;};
  on('advCheckUpdateBtn',async()=>{
    msg('업데이트 확인 중…');
    try{ msg(await invoke('check_update')); }
    catch(e){ msg('업데이트 확인 실패: '+e); }});
  on('advExportLogBtn',async()=>{
    if(!confirm('오류 로그를 파일로 내보낼까요? 토큰·쿠키는 가려집니다.')) return;
    msg('오류 로그 내보내는 중…');
    try{ msg('오류 로그: '+await invoke('export_error_log')); }
    catch(e){ msg('오류 로그 내보내기 실패: '+e); }});
  on('advBackupBtn',async()=>{
    msg('설정 백업 중…');
    // 화면 설정(localStorage)까지 함께 백업해야 복원이 실제로 적용된다.
    const frontend={};
    for(const key of ['bdm-settings','bdm-dir','bdm-advanced','bdm-theme','bdm-lang',
                      'omasongdown-queue-height','omasongdown-queue-collapsed']){
      const v=localStorage.getItem(key);
      if(v!=null) frontend[key]=v;
    }
    try{ msg('설정 백업: '+await invoke('backup_settings',
      {frontend:JSON.stringify(frontend)})); }
    catch(e){ msg('설정 백업 실패: '+e); }});
  on('advRestoreBtn',async()=>{
    const path=document.getElementById('advRestorePath').value.trim();
    if(!path){ msg('복원할 백업 파일 경로를 넣으세요'); return; }
    if(!confirm('현재 설정을 백업 내용으로 바꿀까요?')) return;
    msg('설정 복원 중…');
    try{
      const r=await invoke('restore_settings',{path});
      const applied=window.__omaApplyRestoredAdvanced
        ? window.__omaApplyRestoredAdvanced(r.frontend,r.advanced) : false;
      msg(r.message+(applied?'':' (화면 적용 실패 — 앱을 다시 시작하세요)'));
    }catch(e){ msg('설정 복원 실패: '+e); }});
})();
