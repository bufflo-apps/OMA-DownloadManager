
const $ = id => document.getElementById(id);
const invoke = (c, a) => window.__TAURI_INTERNALS__.invoke(c, a || {});
const esc = s => String(s==null?'':s).replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
let lang = localStorage.getItem('bdm-lang');
if(lang!=='ko'&&lang!=='en') lang='ko'; // 처음 실행(저장된 언어 없음)은 한국어
const bpL=(en,ko)=>lang==='ko'?ko:en; // 공통 진행 상태창 문구
const T = {
 en:{sub:'Download queue with pause & resume',add:'+ Download',saveTo:'Save to',openDir:'Open folder',browse:'Browse',added:'Download started — see the list below.',
  lang:'한국어',empty:'No downloads yet. Paste a URL above.',paste:'Paste',mode:'Mode',
  modeFile:'File (curl/aria2)',modeVideo:'Video/Audio (yt-dlp)',format:'Format',
  subs:'Subtitles (en/ko)',playlist:'Whole playlist',fileName:'File name',
  filePh:'(auto from URL, single file only)',shaPh:'(optional, verify after download)',
  engine:'Engine',engineAuto:'Auto',engineCurl:'curl (1 connection)',engineAria:'aria2c (multi-connection)',
  conn:'Connections',speed:'Speed limit KB/s',retries:'Retries',max:'At once',
  list:'Downloads',search:'Search',clearDone:'Clear completed',
  filters:{all:'All',active:'Active',done:'Done',error:'Error',scheduled:'Scheduled',torrent:'Torrents',video:'Video/Audio',
    archive:'Archives',doc:'Documents',media:'Media',other:'Other'},
  hint:'Pause keeps the partial file; Resume continues where it stopped (server must support resume). '
    +'Downloaded files are never opened or run automatically — "Open folder" only shows the folder. '
    +'Queue is remembered after restart (nothing auto-starts).',
  tools:t=>'Tools — curl: '+(t.curl?'yes ✓':'NO ✗ (sudo apt install curl / sudo pacman -S curl)')
    +' · aria2c: '+(t.aria2c?'yes ✓ multi-connection':'not installed (sudo apt install aria2 / sudo pacman -S aria2)')
    +' · yt-dlp: '+(t.ytdlp?'yes ✓':'not installed (sudo apt install yt-dlp / sudo pacman -S yt-dlp)')
    +' · ffmpeg: '+(t.ffmpeg?'yes ✓':'not installed (needed to merge video / make MP3)'),
  preview:(n,dir,name,mode)=>n===0?'':(mode==='video'
    ?'Will save into: '+dir+'  ·  file name from video title (yt-dlp)'+(n>1?'  ·  '+n+' URLs':'')
    :'Will save: '+dir.replace(/\/+$/,'')+'/'+name+(n>1?'  ·  +'+(n-1)+' more URL(s)':'')
     +'  ·  if a partial file exists it resumes; a complete file is skipped'),
  badUrl:u=>'Not a supported URL (http/https/ftp file, or http/https page in video mode): '+u,
  credWarn:'⚠ URL contains a password (user:pass@). It will be stored in the queue list on this PC.',
  pause:'Pause',resume:'Resume',remove:'Remove',openFolder:'Open folder',copyPath:'Copy path',
  deleteFile:'Delete file',verify:'Verify SHA-256',
  confirmRemove:'Remove from list? The file stays.',
  confirmDelete:(name,size)=>'Delete the downloaded file?\n\n'+name+' ('+size+')\n\nThis cannot be undone.',
  confirmClear:'Remove completed downloads from the list? Files stay.',
  copied:'Copied.',shaOk:'SHA-256 ✓ match',shaBad:'SHA-256 ✗ MISMATCH',shaNone:'No expected SHA-256 saved for this download.',
  st:{queued:'Queued',downloading:'Downloading',paused:'Paused',done:'Done ✓',error:'Error ✗',scheduled:'Scheduled ⏰'},left:'left',
  grab:'Grab links from page',schedule:'Start at (optional)',categoryFolder:'Save into category folder',
  clipboardWatch:'Watch clipboard for URLs',notifyDone:'Notify when done',pauseAll:'Pause all',resumeAll:'Resume all',
  grabbed:n=>'Found '+n+' downloadable link(s) — review, then press Download.',grabNone:'No downloadable links found on that page.',
  clipFound:'URL from clipboard added to the box (not started automatically).',
  changed:'The file on the server changed since the partial download. Force resume and splice onto the old partial file?',
  totalSpeed:'total',torrentFile:'Open .torrent file…',torrent:'Torrent',stop:'Stop',stopAll:'Stop All',
  options:'Options',scheduler:'Scheduler',startQueue:'Start Queue',resumeShort:'Resume',clearShort:'Delete Done',grabShort2:'Grabber',
  dropText:'Drop .torrent files or links to add',
  cols:{name:'File Name',size:'Size',status:'Status',eta:'Time left',rate:'Transfer rate',date:'Date',engine:'Engine'},
  chipActive:n=>n+' active',chipSpeed:v=>'Total '+v,
  ariaReady:'aria2 ready · multi + torrent',ariaBundled:'aria2 bundled · multi + torrent',
  ariaMissing:'aria2 missing · multi/torrent unavailable',ariaGet:'Get aria2',ariaGetting:'Getting aria2…',
  connBadge:n=>n+' conn',peerBadge:n=>n+' peers',details:'Details',
  tabStatus:'Download status',tabSpeed:'Speed Limiter',tabCompletion:'Options on completion',
  dUrl:'URL / source',dStatus:'Status',dSize:'File size',dDownloaded:'Downloaded',dRate:'Transfer rate',
  dLeft:'Time left',dResume:'Resume capability',yes:'Yes',no:'No',unknown:'Unknown',
  showDetails:'Show details >>',hideDetails:'Hide details <<',cancel:'Cancel',
  dEngine:'Engine',dPath:'Save folder',dCategory:'Category',dConnections:'Connections / peers',
  speedNote:v=>'Current limit for this download: '+(v?v+' KB/s':'unlimited')
    +'. The Speed limit box in Options applies to newly added downloads; a running aria2/curl process cannot be re-limited live here.',
  completionNote:(notify,sha)=>'Notify when done: '+(notify?'on':'off')
    +' · SHA-256 verify after download: '+(sha?'saved for this file':'not set')
    +'. Downloaded files are never opened or run automatically.',
  clipboardAuto:'Auto-add copied download URLs',
  clipAutoAdded:n=>'Copied URL auto-added ('+n+').',
  clipTool:t=>' · clipboard: '+(t.clipboard_available?t.clipboard+' ✓ (background watch)':'no wl-paste/xclip — install wl-clipboard (Wayland) or xclip (X11) for background watch'),
  browserTitle:'Browser integration',bridgeEnabled:'Local bridge (127.0.0.1:17890)',
  bridgeToken:'Pairing token',copyToken:'Copy token',regenToken:'Regenerate',
  regenConfirm:'Regenerate the pairing token? The browser extension must be updated with the new token.',
  bridgeOn:'bridge on',bridgeOff:'bridge off / not running',
  protocolTest:'Test oma-download:// link',
  browserHint:'Load browser-extension/ in your browser (see its README), paste this token in the extension options, then right-click a link → “Download with OMA-DownloadManager”. Run install-browser-integration.sh once for oma-download:// links.',
  browserAdded:n=>'Received '+n+' download(s) from the browser.',
  startTrayTitle:'Start / tray',autostart:'Start at login',
  startMinimized:'Start minimized (tray only)',
  closeToTray:'Close button hides to tray',
  minimizeToTray:'Minimize hides to tray',
  startTrayHint:'Tray icon: left-click shows/hides, right-click for menu. Downloads, clipboard watch and the browser bridge keep running while hidden. On GNOME the tray icon may need the AppIndicator extension.',
  startTrayStatus:(auto,tray)=>(auto?'autostart on':'autostart off')+' · '+(tray?'tray ready':'tray unavailable'),
  menuFile:'File',menuEdit:'Edit',menuHelp:'Help',sideTitle:'Categories',help:'How it works',grabShort:'Grab links',ready:'Ready'},
 ko:{sub:'일시정지·이어받기 다운로드 대기열',add:'+ 다운로드',saveTo:'저장 폴더',openDir:'폴더 열기',browse:'폴더 선택',added:'다운로드를 시작했습니다 — 아래 목록에서 확인하세요.',
  lang:'English',empty:'아직 다운로드가 없습니다. 위에 주소를 붙여넣으세요.',paste:'붙여넣기',mode:'방식',
  modeFile:'파일 (curl/aria2)',modeVideo:'영상/음성 (yt-dlp)',format:'형식',
  subs:'자막 (en/ko)',playlist:'재생목록 전체',fileName:'파일명',
  filePh:'(주소 기준 자동, 단일 파일만)',shaPh:'(선택, 완료 후 검증)',
  engine:'엔진',engineAuto:'자동',engineCurl:'curl (연결 1개)',engineAria:'aria2c (다중 연결)',
  conn:'연결 수',speed:'속도 제한 KB/s',retries:'재시도',max:'동시 개수',
  list:'다운로드 목록',search:'검색',clearDone:'완료 항목 지우기',
  filters:{all:'전체',active:'진행 중',done:'완료',error:'오류',scheduled:'예약',torrent:'토렌트',video:'영상/음성',
    archive:'압축파일',doc:'문서',media:'미디어',other:'기타'},
  hint:'일시정지하면 부분 파일이 남고, 이어받기는 멈춘 곳부터 계속합니다(서버가 이어받기를 지원해야 함). '
    +'받은 파일은 자동으로 열거나 실행하지 않습니다 — "폴더 열기"는 폴더만 보여줍니다. '
    +'대기열은 재시작 후에도 기억되며, 자동으로 시작되지는 않습니다.',
  tools:t=>'도구 — curl: '+(t.curl?'있음 ✓':'없음 ✗ (sudo apt install curl / sudo pacman -S curl)')
    +' · aria2c: '+(t.aria2c?'있음 ✓ 다중 연결':'미설치 (sudo apt install aria2 / sudo pacman -S aria2)')
    +' · yt-dlp: '+(t.ytdlp?'있음 ✓':'미설치 (sudo apt install yt-dlp / sudo pacman -S yt-dlp)')
    +' · ffmpeg: '+(t.ffmpeg?'있음 ✓':'미설치 (영상 합치기/MP3 변환에 필요)'),
  preview:(n,dir,name,mode)=>n===0?'':(mode==='video'
    ?'저장 폴더: '+dir+'  ·  파일명은 영상 제목 기준 (yt-dlp)'+(n>1?'  ·  주소 '+n+'개':'')
    :'저장 위치: '+dir.replace(/\/+$/,'')+'/'+name+(n>1?'  ·  외 주소 '+(n-1)+'개':'')
     +'  ·  부분 파일이 있으면 이어받고, 완료된 파일은 건너뜁니다'),
  badUrl:u=>'지원하지 않는 주소입니다 (http/https/ftp 파일, 영상 방식은 http/https 페이지): '+u,
  credWarn:'⚠ 주소에 비밀번호(user:pass@)가 들어 있습니다. 이 PC의 대기열 목록에 저장됩니다.',
  pause:'일시정지',resume:'이어받기',remove:'목록에서 제거',openFolder:'폴더 열기',copyPath:'경로 복사',
  deleteFile:'파일 삭제',verify:'SHA-256 검증',
  confirmRemove:'목록에서 제거할까요? 파일은 남습니다.',
  confirmDelete:(name,size)=>'받은 파일을 삭제할까요?\n\n'+name+' ('+size+')\n\n되돌릴 수 없습니다.',
  confirmClear:'완료된 다운로드를 목록에서 지울까요? 파일은 남습니다.',
  copied:'복사했습니다.',shaOk:'SHA-256 ✓ 일치',shaBad:'SHA-256 ✗ 불일치',shaNone:'이 다운로드에 저장된 SHA-256이 없습니다.',
  st:{queued:'대기',downloading:'받는 중',paused:'일시정지',done:'완료 ✓',error:'오류 ✗',scheduled:'예약 ⏰'},left:'남음',
  grab:'페이지에서 링크 수집',schedule:'시작 시각 (선택)',categoryFolder:'분류 폴더에 저장',
  clipboardWatch:'클립보드 주소 감시',notifyDone:'완료 알림',pauseAll:'전부 일시정지',resumeAll:'전부 이어받기',
  grabbed:n=>'받을 수 있는 링크 '+n+'개를 찾았습니다 — 확인 후 다운로드를 누르세요.',grabNone:'그 페이지에서 받을 수 있는 링크를 못 찾았습니다.',
  clipFound:'클립보드 주소를 입력칸에 넣었습니다 (자동 시작은 안 합니다).',
  changed:'부분 파일을 받은 뒤 서버 파일이 바뀌었습니다. 강제로 이어받아 옛 부분 파일에 붙일까요?',
  totalSpeed:'합계',torrentFile:'.torrent 파일 열기…',torrent:'토렌트',stop:'중지',stopAll:'전부 중지',
  options:'옵션',scheduler:'예약',startQueue:'대기열 시작',resumeShort:'이어받기',clearShort:'완료 삭제',grabShort2:'링크 수집',
  dropText:'.torrent 파일이나 링크를 놓으면 추가됩니다',
  cols:{name:'파일명',size:'크기',status:'상태',eta:'남은 시간',rate:'전송 속도',date:'날짜',engine:'엔진'},
  chipActive:n=>'진행 중 '+n+'개',chipSpeed:v=>'합계 '+v,
  ariaReady:'aria2 준비됨 · 다중+토렌트',ariaBundled:'aria2 내장 · 다중+토렌트',
  ariaMissing:'aria2 없음 · 다중/토렌트 불가',ariaGet:'aria2 받기',ariaGetting:'aria2 받는 중…',
  connBadge:n=>'연결 '+n,peerBadge:n=>'피어 '+n,details:'상세',
  tabStatus:'다운로드 상태',tabSpeed:'속도 제한',tabCompletion:'완료 시 옵션',
  dUrl:'주소 / 원본',dStatus:'상태',dSize:'파일 크기',dDownloaded:'받은 양',dRate:'전송 속도',
  dLeft:'남은 시간',dResume:'이어받기 가능',yes:'예',no:'아니요',unknown:'모름',
  showDetails:'자세히 보기 >>',hideDetails:'자세히 숨기기 <<',cancel:'취소',
  dEngine:'엔진',dPath:'저장 폴더',dCategory:'분류',dConnections:'연결 / 피어',
  speedNote:v=>'이 다운로드의 현재 제한: '+(v?v+' KB/s':'제한 없음')
    +'. 옵션의 속도 제한 입력칸은 새로 추가하는 다운로드에 적용됩니다. 실행 중인 aria2/curl 프로세스의 제한을 여기서 실시간으로 바꿀 수는 없습니다.',
  completionNote:(notify,sha)=>'완료 알림: '+(notify?'켬':'끔')
    +' · 완료 후 SHA-256 검증: '+(sha?'이 파일에 저장됨':'설정 안 함')
    +'. 받은 파일은 자동으로 열거나 실행하지 않습니다.',
  clipboardAuto:'복사한 다운로드 주소 자동 추가',
  clipAutoAdded:n=>'복사한 주소를 자동으로 추가했습니다 ('+n+'개).',
  clipTool:t=>' · 클립보드: '+(t.clipboard_available?t.clipboard+' ✓ (백그라운드 감시)':'wl-paste/xclip 없음 — 백그라운드 감시는 wl-clipboard(Wayland) 또는 xclip(X11) 설치 필요'),
  browserTitle:'브라우저 연동',bridgeEnabled:'로컬 브리지 (127.0.0.1:17890)',
  bridgeToken:'페어링 토큰',copyToken:'토큰 복사',regenToken:'새로 발급',
  regenConfirm:'페어링 토큰을 새로 발급할까요? 브라우저 확장에도 새 토큰을 다시 넣어야 합니다.',
  bridgeOn:'브리지 켜짐',bridgeOff:'브리지 꺼짐/미실행',
  protocolTest:'oma-download:// 링크 테스트',
  browserHint:'브라우저에 browser-extension/ 폴더를 불러오고(그 폴더 README 참고) 확장 옵션에 이 토큰을 붙여넣으면, 링크 우클릭 → “OMA-DownloadManager로 다운로드”를 쓸 수 있어요. oma-download:// 링크는 install-browser-integration.sh를 한 번 실행하세요.',
  browserAdded:n=>'브라우저에서 다운로드 '+n+'개를 받았습니다.',
  startTrayTitle:'시작 / 트레이',autostart:'로그인 시 자동 실행',
  startMinimized:'최소화된 상태로 시작 (트레이에만 표시)',
  closeToTray:'닫기 버튼을 누르면 트레이로 숨기기',
  minimizeToTray:'최소화하면 트레이로 숨기기',
  startTrayHint:'트레이 아이콘: 왼쪽 클릭은 보이기/숨기기, 오른쪽 클릭은 메뉴입니다. 숨겨진 동안에도 다운로드·클립보드 감시·브라우저 연동은 계속 동작합니다. GNOME에서는 트레이 아이콘 표시에 AppIndicator 확장이 필요할 수 있어요.',
  startTrayStatus:(auto,tray)=>(auto?'자동 실행 켬':'자동 실행 끔')+' · '+(tray?'트레이 준비됨':'트레이 사용 불가'),
  menuFile:'파일',menuEdit:'편집',menuHelp:'도움말',sideTitle:'분류',help:'사용법',grabShort:'링크 수집',ready:'준비'}
};

/*PURE-START*/
function parseUrls(text){
  return String(text||'').split(/[\n\r]+/).map(s=>s.trim()).filter(Boolean);
}
function isLocalTorrent(url){
  const u=String(url||'').trim().toLowerCase();
  return u.endsWith('.torrent')&&(u.startsWith('/')||u.startsWith('~/')||u.startsWith('file://'));
}
function validateUrl(url,mode){
  if(!url) return false;
  if(mode!=='video'&&isLocalTorrent(url)) return !/[\u0000-\u001f]/.test(url);
  if(/\s/.test(url)) return false;
  const u=url.toLowerCase();
  if(mode==='video') return u.startsWith('http://')||u.startsWith('https://');
  if(u.startsWith('magnet:?')) return u.includes('xt=urn:btih:');
  return u.startsWith('http://')||u.startsWith('https://')||u.startsWith('ftp://')||u.startsWith('ftps://');
}
function hasCredentials(url){
  const m=String(url).match(/^[a-z]+:\/\/([^/@]+)@/i);
  return !!(m&&m[1].includes(':'));
}
function sanitizeFilename(name){
  let base=String(name||'').replace(/\\/g,'/').split('/').pop().trim();
  base=base.replace(/[\u0000-\u001f<>:"|?*]/g,'_').replace(/^\.+/, '').trim();
  return base&&base!=='..'?base:'download.bin';
}
function filenameFromUrl(url){
  if(isLocalTorrent(url)||/\.torrent($|[?#])/i.test(String(url))){
    const clean=String(url).split(/[?#]/)[0];
    let last=clean.split('/').pop()||'';
    try{ last=decodeURIComponent(last); }catch(e){}
    return sanitizeFilename(last.replace(/\.torrent$/i,''))||'torrent-download';
  }
  if(String(url).toLowerCase().startsWith('magnet:?')){
    const m=String(url).match(/[?&]dn=([^&]+)/);
    if(m){ try{ return sanitizeFilename(decodeURIComponent(m[1].replace(/\+/g,' '))); }catch(e){} }
    return 'magnet-download';
  }
  const clean=String(url).split(/[?#]/)[0];
  let last=clean.split('/').pop()||'';
  try{ last=decodeURIComponent(last); }catch(e){}
  return sanitizeFilename(last);
}
function categoryOf(job){
  if(job.category) return job.category;
  if(job.torrent) return 'torrent';
  if(job.mode==='video') return 'video';
  const _fn=String(job.filename); const _dot=_fn.lastIndexOf('.');
  const ext=_dot>0?_fn.slice(_dot+1).toLowerCase():'';
  if(['zip','tar','gz','xz','bz2','7z','rar','zst','iso','img','appimage','deb','rpm'].includes(ext)) return 'archive';
  if(['pdf','doc','docx','xls','xlsx','ppt','pptx','txt','md','epub','csv','hwp'].includes(ext)) return 'doc';
  if(['mp4','mkv','webm','avi','mov','ts','mp3','flac','ogg','opus','wav','m4a','jpg','jpeg','png','gif','webp','svg','avif'].includes(ext)) return 'media';
  return 'other';
}
function fmtSize(n){ if(!n) return '0 B'; if(n>1073741824) return (n/1073741824).toFixed(2)+' GB';
  if(n>1048576) return (n/1048576).toFixed(1)+' MB'; if(n>1024) return (n/1024).toFixed(0)+' KB'; return n+' B'; }
function extractUrlsFromText(text){
  const src=String(text||'').slice(0,65536), lower=src.toLowerCase(), out=[];
  for(const scheme of ['https://','http://','ftps://','ftp://','magnet:?']){
    let pos=0;
    while(true){
      const found=lower.indexOf(scheme,pos); if(found<0) break;
      const rest=src.slice(found);
      const m=rest.match(/^[^\s"'<>()\]{}|]+/);
      let cand=m?m[0]:'';
      cand=cand.replace(/[.,;:!?]+$/,'');
      if(scheme==='magnet:?'&&!cand.toLowerCase().includes('xt=urn:btih:')) cand=m?m[0]:'';
      if(cand&&validateUrl(cand,'file')&&!out.includes(cand)){ out.push(cand); if(out.length>=20) return out; }
      pos=found+scheme.length;
    }
  }
  return out;
}
function isDirectDownloadUrl(url){
  const u=String(url||'').toLowerCase();
  if(u.startsWith('magnet:?')) return u.includes('xt=urn:btih:');
  if(isLocalTorrent(u)) return true;
  const clean=u.split(/[?#]/)[0];
  const ext=(clean.split('.').pop()||'');
  return ['zip','tar','gz','xz','bz2','7z','rar','zst','iso','img','appimage','deb','rpm','apk','msi','exe','dmg','pkg',
    'pdf','epub','mp4','mkv','webm','avi','mov','mp3','flac','ogg','wav','m4a','torrent'].includes(ext);
}
/*PURE-END*/

function load(k,d){ try{ return JSON.parse(localStorage.getItem(k))||d; }catch(e){ return d; } }
const settings=Object.assign({engine:'auto',connections:16,speedLimit:0,retries:3,maxActive:3,mode:'file',format:'best',categoryFolder:false,clipboardWatch:false,clipboardAutoAdd:false,bridgeEnabled:true,notifyDone:true,autostart:false,startMinimized:false,closeToTray:false,minimizeToTray:false},
  load('bdm-settings',{}));
let shaByKey=load('bdm-sha',{});           // path -> expected sha256
let lastSaved='';
$('dir').value=localStorage.getItem('bdm-dir')||'';
$('mode').value=settings.mode; $('format').value=settings.format;
$('engine').value=settings.engine; $('connections').value=settings.connections;
$('speedLimit').value=settings.speedLimit; $('retries').value=settings.retries;
$('maxActive').value=settings.maxActive;
$('categoryFolder').checked=!!settings.categoryFolder;
$('clipboardWatch').checked=!!settings.clipboardWatch;
$('clipboardAutoAdd').checked=!!settings.clipboardAutoAdd;
$('bridgeEnabled').checked=settings.bridgeEnabled!==false;
$('notifyDone').checked=settings.notifyDone!==false;
$('autostart').checked=!!settings.autostart;
$('startMinimized').checked=!!settings.startMinimized;
$('closeToTray').checked=!!settings.closeToTray;
$('minimizeToTray').checked=!!settings.minimizeToTray;
function saveSettings(){
  Object.assign(settings,{mode:$('mode').value,format:$('format').value,engine:$('engine').value,
    connections:Math.min(32,Math.max(1,parseInt($('connections').value,10)||16)),
    speedLimit:parseInt($('speedLimit').value,10)||0,
    retries:parseInt($('retries').value,10)||0,
    maxActive:Math.min(10,Math.max(1,parseInt($('maxActive').value,10)||3)),
    categoryFolder:$('categoryFolder').checked,clipboardWatch:$('clipboardWatch').checked,
    clipboardAutoAdd:$('clipboardAutoAdd').checked,bridgeEnabled:$('bridgeEnabled').checked,
    notifyDone:$('notifyDone').checked,autostart:$('autostart').checked,
    startMinimized:$('startMinimized').checked,closeToTray:$('closeToTray').checked,
    minimizeToTray:$('minimizeToTray').checked});
  localStorage.setItem('bdm-settings',JSON.stringify(settings));
  localStorage.setItem('bdm-dir',$('dir').value);
}
function applyLang(){ const t=T[lang]; document.documentElement.lang=lang;
  $('sub').textContent=t.sub; $('addLabel').textContent=t.add; $('dirLabel').textContent=t.saveTo;
  $('openDirLabel').textContent=t.openDir; $('browseLabel').textContent=t.browse;
  $('browseDirBtn').dataset.tip=t.browse; $('langBtn').textContent=t.lang; $('emptyText').textContent=t.empty;
  $('hint').textContent=t.hint; $('pasteLabel').textContent=t.paste; $('modeLabel').textContent=t.mode;
  $('mode').options[0].textContent=t.modeFile; $('mode').options[1].textContent=t.modeVideo;
  $('formatLabel').textContent=t.format; $('subsLabel').textContent=t.subs;
  $('playlistLabel').textContent=t.playlist; $('fileLabel').textContent=t.fileName;
  $('filename').placeholder=t.filePh; $('sha256').placeholder=t.shaPh;
  $('engineLabel').textContent=t.engine; $('engine').options[0].textContent=t.engineAuto;
  $('engine').options[1].textContent=t.engineCurl; $('engine').options[2].textContent=t.engineAria;
  $('connLabel').textContent=t.conn; $('speedLabel').textContent=t.speed;
  $('retryLabel').textContent=t.retries; $('maxLabel').textContent=t.max;
  $('listTitle').textContent=t.list; $('search').placeholder=t.search;
  $('clearDoneLabel').textContent=t.clearShort;
  $('grabLabel').textContent=t.grabShort2;
  // 도구모음 마우스오버 툴팁(data-tip)도 언어에 맞춰 바꾼다 (빠른 툴팁)
  $('torrentLabel').textContent=t.torrent; $('stopAllLabel').textContent=t.stopAll;
  $('optionsLabel').textContent=t.options; $('schedulerLabel').textContent=t.scheduler;
  $('startQueueLabel').textContent=t.startQueue; $('dropText').textContent=t.dropText;
  $('colName').textContent=t.cols.name; $('colSize').textContent=t.cols.size;
  $('colStatus').textContent=t.cols.status; $('colEta').textContent=t.cols.eta;
  $('colRate').textContent=t.cols.rate; $('colDate').textContent=t.cols.date;
  $('colEngine').textContent=t.cols.engine;
  $('tabStatus').textContent=t.tabStatus; $('tabSpeed').textContent=t.tabSpeed;
  $('tabCompletion').textContent=t.tabCompletion; $('detailCancel').textContent=t.cancel;
  const tips={addBtn:t.add+' (Ctrl+Enter)',torrentBtn:t.torrentFile,pasteBtn:t.paste,grabBtn:t.grab,
    pauseAllBtn:t.pauseAll,stopAllBtn:t.stopAll,resumeAllBtn:t.resumeAll,startQueueBtn:t.startQueue,
    optionsBtn:t.options,schedulerBtn:t.scheduler,
    clearDoneBtn:t.clearDone,openDirBtn:t.openDir};
  for(const id in tips) $(id).dataset.tip=tips[id];
  // 테마 이름도 언어에 맞춰 바꾼다
  const thNames=lang==='ko'
    ?{dark:'어두운',calm:'차분한',n:{'dark-green':'다크그린',navy:'곤색','dark-gray':'다크그레이',caramel:'카페 카라멜','light-gray':'연한그레이',slate:'슬레이트 블루'}}
    :{dark:'Dark',calm:'Calm',n:{'dark-green':'Dark Green',navy:'Navy','dark-gray':'Dark Gray',caramel:'Cafe Caramel','light-gray':'Light Gray',slate:'Slate Blue'}};
  $('themeDark').label=thNames.dark; $('themeCalm').label=thNames.calm;
  for(const o of $('theme').options) o.textContent=thNames.n[o.value]||o.value; $('scheduleLabel').textContent=t.schedule;
  $('categoryLabel').textContent=t.categoryFolder; $('clipboardLabel').textContent=t.clipboardWatch;
  $('clipboardAutoLabel').textContent=t.clipboardAuto;
  $('browserTitle').textContent=t.browserTitle; $('bridgeEnabledLabel').textContent=t.bridgeEnabled;
  $('bridgeTokenLabel').textContent=t.bridgeToken; $('bridgeCopyBtn').textContent=t.copyToken;
  $('bridgeRegenBtn').textContent=t.regenToken; $('protocolTestLink').textContent=t.protocolTest;
  $('browserHint').textContent=t.browserHint; refreshBridgeInfo();
  $('startTrayTitle').textContent=t.startTrayTitle;
  $('autostartLabel').textContent=t.autostart;
  $('startMinimizedLabel').textContent=t.startMinimized;
  $('closeToTrayLabel').textContent=t.closeToTray;
  $('minimizeToTrayLabel').textContent=t.minimizeToTray;
  $('startTrayHint').textContent=t.startTrayHint;
  invoke('set_ui_language',{lang}).catch(()=>{});
  refreshStartTray();
  $('notifyLabel').textContent=t.notifyDone; $('pauseAllLabel').textContent=t.stop;
  $('resumeAllLabel').textContent=t.resumeShort;
  $('menuFile').textContent=t.menuFile; $('menuEdit').textContent=t.menuEdit;
  $('menuHelp').textContent=t.menuHelp; $('sideTitle').textContent=t.sideTitle;
  document.querySelectorAll('[data-i18n]').forEach(el=>{ el.textContent=t[el.dataset.i18n]||el.textContent; });
  buildSideFilters();
  for(const o of $('filter').options) o.textContent=t.filters[o.value]||o.value;
  updateMode(); updatePreview(); refreshTools(); }
function updateMode(){ const video=$('mode').value==='video';
  $('formatWrap').hidden=!video; $('subsWrap').hidden=!video; $('playlistWrap').hidden=!video;
  $('filename').disabled=video; $('engine').disabled=video; }
let toolsState=null;
async function refreshTools(){
  const tools=await invoke('tool_status').catch(()=>null);
  if(tools){ toolsState=tools; $('toolsInfo').textContent=T[lang].tools(tools)+T[lang].clipTool(tools);
    const chip=$('chipAria');
    chip.textContent=tools.aria2c?(tools.aria2c_bundled?T[lang].ariaBundled:T[lang].ariaReady):T[lang].ariaMissing;
    chip.classList.toggle('warn',!tools.aria2c); chip.classList.toggle('ok',!!tools.aria2c);
    const btn=$('installAria'); btn.hidden=!!tools.aria2c; btn.textContent=T[lang].ariaGet;
  }
}
$('installAria').onclick=async()=>{
  const btn=$('installAria'); btn.disabled=true; btn.textContent=T[lang].ariaGetting;
  try{ const msg=await invoke('install_aria2'); alert(msg); }
  catch(e){ alert(String(e)); }
  btn.disabled=false; refreshTools();
};
function updatePreview(){ const t=T[lang];
  const urls=parseUrls($('url').value);
  const name=$('filename').value.trim()&&urls.length===1
    ?sanitizeFilename($('filename').value):(urls.length?filenameFromUrl(urls[0]):'');
  $('preview').textContent=t.preview(urls.length,$('dir').value||'~/Downloads',name,$('mode').value)
    +(urls.some(hasCredentials)?'\n'+t.credWarn:'');
}
$('langBtn').onclick=()=>{ lang=lang==='en'?'ko':'en'; localStorage.setItem('bdm-lang',lang); applyLang(); tick(); };
for(const id of ['url','dir','filename']) $(id).addEventListener('input',updatePreview);
for(const id of ['mode','format','engine','connections','speedLimit','retries','maxActive','categoryFolder','clipboardWatch','clipboardAutoAdd','bridgeEnabled','notifyDone','autostart','startMinimized','closeToTray','minimizeToTray'])
  $(id).addEventListener('change',()=>{ saveSettings(); updateMode(); updatePreview();
    invoke('set_max_active',{maxActive:settings.maxActive}).catch(()=>{});
    if(id==='clipboardWatch') invoke('set_clipboard_watch',{enabled:settings.clipboardWatch}).catch(()=>{});
    if(id==='bridgeEnabled') invoke('set_bridge_enabled',{enabled:settings.bridgeEnabled})
      .then(()=>refreshBridgeInfo()).catch(()=>{});
    if(id==='autostart') invoke('set_autostart',
        {enabled:settings.autostart,startMinimized:settings.startMinimized})
      .then(()=>refreshStartTray())
      .catch(e=>{ $('msg').textContent=String(e); refreshStartTray(); });
    if(id==='startMinimized'||id==='closeToTray'||id==='minimizeToTray')
      invoke('set_window_behavior',{closeToTray:settings.closeToTray,
        minimizeToTray:settings.minimizeToTray,
        startMinimized:settings.startMinimized})
      .then(()=>refreshStartTray())
      .catch(e=>{ $('msg').textContent=String(e); refreshStartTray(); });
  });
$('search').addEventListener('input',tick);
$('filter').addEventListener('change',tick);
$('pasteBtn').onclick=async()=>{ try{ const text=await navigator.clipboard.readText();
  if(text){ $('url').value=($('url').value?$('url').value+'\n':'')+text.trim(); updatePreview(); }
}catch(e){ $('url').focus(); } };
$('grabBtn').onclick=async()=>{ const t=T[lang];
  const first=parseUrls($('url').value)[0];
  if(!first){ $('url').focus(); return; }
  BuffloProgress.start('grab',bpL('Grabbing links','링크 수집 중'),first);
  try{ const links=await invoke('grab_links',{url:first});
    if(links.length){ $('url').value=links.join('\n'); $('msg').textContent=t.grabbed(links.length); }
    else $('msg').textContent=t.grabNone;
    updatePreview();
    BuffloProgress.done('grab',bpL('Grab links · Done','링크 수집 · 완료'),$('msg').textContent,
      {done:links.length,total:links.length});
  }catch(e){ $('msg').textContent=String(e);
    BuffloProgress.error('grab',bpL('Grab links · Failed','링크 수집 · 실패'),String(e)); } };
$('pauseAllBtn').onclick=async()=>{
  BuffloProgress.start('pauseAll',bpL('Pausing all','전부 일시정지 중'),'');
  try{ await invoke('pause_all');
    BuffloProgress.done('pauseAll',bpL('Pause all · Done','전부 일시정지 · 완료'),'');
  }catch(e){ $('msg').textContent=String(e);
    BuffloProgress.error('pauseAll',bpL('Pause all · Failed','전부 일시정지 · 실패'),String(e)); }
  tick(); };
$('resumeAllBtn').onclick=async()=>{
  BuffloProgress.start('resumeAll',bpL('Resuming all','전부 이어받는 중'),'');
  try{ await invoke('resume_all');
    BuffloProgress.done('resumeAll',bpL('Resume all · Done','전부 이어받기 · 완료'),'');
  }catch(e){ $('msg').textContent=String(e);
    BuffloProgress.error('resumeAll',bpL('Resume all · Failed','전부 이어받기 · 실패'),String(e)); }
  tick(); };
let lastClip='';
/* ---- v6 chrome (BuffloZip v25 sizes + tooltips): theme, menubar, sidebar filters ---- */
(function(){
  const sel=$('theme'); sel.value=document.documentElement.dataset.theme||'caramel';
  sel.onchange=()=>{ document.documentElement.dataset.theme=sel.value;
    localStorage.setItem('bdm-theme',sel.value); tick(); };
  document.querySelectorAll('.menu > button').forEach(btn=>{
    btn.onclick=e=>{ e.stopPropagation(); const m=btn.parentElement, was=m.classList.contains('open');
      document.querySelectorAll('.menu.open').forEach(x=>x.classList.remove('open'));
      if(!was) m.classList.add('open'); };
    btn.onmouseenter=()=>{ if(document.querySelector('.menu.open')){
      document.querySelectorAll('.menu.open').forEach(x=>x.classList.remove('open'));
      btn.parentElement.classList.add('open'); } };
  });
  document.addEventListener('click',()=>document.querySelectorAll('.menu.open').forEach(x=>x.classList.remove('open')));
  const acts={add:()=>$('addBtn').click(),torrent:()=>$('torrentBtn').click(),paste:()=>$('pasteBtn').click(),grab:()=>$('grabBtn').click(),
    openDir:()=>$('openDirBtn').click(),pauseAll:()=>$('pauseAllBtn').click(),
    resumeAll:()=>$('resumeAllBtn').click(),clearDone:()=>$('clearDoneBtn').click(),
    help:()=>{ $('msg').textContent=T[lang].hint; }};
  document.querySelectorAll('[data-act]').forEach(b=>b.onclick=()=>{ if(acts[b.dataset.act]) acts[b.dataset.act](); });
})();
const SVG_P={
  all:'<path d="M12 4v11m0 0 4.5-4.5M12 15 7.5 10.5"/><path d="M4 19h16"/>',
  active:'<circle cx="12" cy="12" r="8.5"/><path d="M10 8.5v7l6-3.5z"/>',
  done:'<circle cx="12" cy="12" r="8.5"/><path d="m8.5 12.5 2.5 2.5 4.5-5"/>',
  error:'<circle cx="12" cy="12" r="8.5"/><path d="m9 9 6 6M15 9l-6 6"/>',
  scheduled:'<circle cx="12" cy="12" r="8.5"/><path d="M12 7v5l3.5 2"/>',
  torrent:'<path d="M6 4v7a6 6 0 0 0 12 0V4"/><path d="M6 4h4v5H6zM14 4h4v5h-4z"/>',
  video:'<rect x="3" y="6" width="13" height="12" rx="2"/><path d="m16 10 5-3v10l-5-3"/>',
  archive:'<rect x="4" y="4" width="16" height="16" rx="2"/><path d="M12 4v4M10 8h4M10 12h4"/>',
  doc:'<path d="M7 3h7l4 4v14H7z"/><path d="M14 3v4h4M10 12h5M10 16h5"/>',
  media:'<path d="M9 18V6l10-2v11"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="16.5" cy="15" r="2.5"/>',
  other:'<path d="M4 8l8-4 8 4v8l-8 4-8-4z"/><path d="M4 8l8 4 8-4M12 12v8"/>',
  folder:'<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>'};
function svgIcon(name,cls){
  return '<svg class="svg-ic '+(cls||'')+'" viewBox="0 0 24 24" fill="none" stroke="currentColor" '
    +'stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">'
    +(SVG_P[name]||SVG_P.other)+'</svg>';
}
let lastJobs=[];
function sideCount(value){
  if(value==='all') return lastJobs.length;
  if(value==='active') return lastJobs.filter(j=>j.status==='downloading'||j.status==='queued').length;
  if(['done','error','scheduled'].includes(value)) return lastJobs.filter(j=>j.status===value).length;
  return lastJobs.filter(j=>categoryOf(j)===value).length;
}
function buildSideFilters(){
  const t=T[lang], wrap=$('sideFilters'); wrap.innerHTML='';
  for(const o of $('filter').options){
    const b=document.createElement('button'); b.className='side-filter'+(o.value===$('filter').value?' active':'');
    const tree=['archive','doc','media','video','torrent','other'].includes(o.value)?' tree':'';
    b.className+=tree;
    b.innerHTML=svgIcon(o.value,'small')+'<span class="side-name"></span><span class="side-count"></span>';
    b.querySelector('.side-name').textContent=t.filters[o.value]||o.value;
    b.querySelector('.side-count').textContent=sideCount(o.value);
    b.onclick=()=>{ $('filter').value=o.value; buildSideFilters(); tick(); };
    wrap.appendChild(b);
  }
}

setInterval
/* ---- v10: torrent picker, drag & drop, paste magnet, detail dialog ---- */
$('stopAllBtn').onclick=()=>$('pauseAllBtn').click();
$('startQueueBtn').onclick=()=>$('resumeAllBtn').click();
$('optionsBtn').onclick=()=>{ $('addPanel').scrollIntoView({behavior:'smooth'});
  $('connections').focus(); $('connections').select(); };
$('schedulerBtn').onclick=()=>{ $('addPanel').scrollIntoView({behavior:'smooth'});
  $('scheduleAt').focus(); if($('scheduleAt').showPicker) try{$('scheduleAt').showPicker();}catch(e){} };
$('torrentBtn').onclick=async()=>{
  try{ const files=await invoke('pick_torrent_files',{current:$('dir').value});
    if(files&&files.length){
      $('url').value=($('url').value?$('url').value+'\n':'')+files.join('\n');
      $('mode').value='file'; updateMode(); updatePreview(); add();
    }
  }catch(e){ $('msg').textContent=String(e); }
};
function addDroppedLines(lines){
  const fresh=lines.map(x=>String(x).trim()).filter(x=>x&&(validateUrl(x,'file')));
  if(!fresh.length) return;
  $('url').value=($('url').value?$('url').value+'\n':'')+fresh.join('\n');
  $('mode').value='file'; updateMode(); updatePreview(); add();
}
let dragDepth=0;
window.addEventListener('dragenter',e=>{ e.preventDefault(); dragDepth++;
  $('dropOverlay').hidden=false; });
window.addEventListener('dragover',e=>{ e.preventDefault(); });
window.addEventListener('dragleave',e=>{ e.preventDefault();
  if(--dragDepth<=0){ dragDepth=0; $('dropOverlay').hidden=true; } });
window.addEventListener('drop',e=>{ e.preventDefault(); dragDepth=0;
  $('dropOverlay').hidden=true;
  const dt=e.dataTransfer; if(!dt) return;
  const paths=[];
  for(const f of dt.files||[]){ if(f.path) paths.push(f.path); }
  const text=dt.getData('text/plain')||dt.getData('text/uri-list')||'';
  addDroppedLines(paths.concat(parseUrls(text)));
});
try{
  const listenEv2=(event,handler)=>window.__TAURI_INTERNALS__.invoke('plugin:event|listen',
    {event,target:{kind:'Any'},handler:window.__TAURI_INTERNALS__.transformCallback(handler)});
  {
    listenEv2('tauri://drag-drop',ev=>{
      $('dropOverlay').hidden=true; dragDepth=0;
      const paths=(ev.payload&&ev.payload.paths)||[];
      addDroppedLines(paths);
    });
    listenEv2('tauri://drag-enter',()=>{ $('dropOverlay').hidden=false; });
    listenEv2('tauri://drag-leave',()=>{ $('dropOverlay').hidden=true; });
  }
}catch(e){}
document.addEventListener('paste',e=>{
  const tag=(e.target&&e.target.tagName)||'';
  if(tag==='INPUT'||tag==='TEXTAREA') return;
  const text=(e.clipboardData&&e.clipboardData.getData('text')||'').trim();
  if(text&&validateUrl(text,'file')){ e.preventDefault(); addDroppedLines([text]); }
});
let detailId=null, detailTab='status', detailMore=false;
function fmtRate(kbps){ return kbps>1024?(kbps/1024).toFixed(2)+' MB/s':(kbps||0).toFixed(0)+' KB/s'; }
function etaText(j){ const t=T[lang];
  if(j.status!=='downloading'||!j.speed_kbps||!j.total||j.mode==='video') return '—';
  const sec=Math.max(0,(j.total-j.done_bytes)/1024/j.speed_kbps);
  return sec>3600?(sec/3600).toFixed(1)+' h':sec>60?Math.ceil(sec/60)+' min':Math.ceil(sec)+' sec';
}
function openDetail(id){ detailId=id; detailMore=false;
  $('detailBackdrop').hidden=false;
  const j=lastJobs.find(x=>x.id===id); if(j) renderDetail(j);
}
function closeDetail(){ detailId=null; $('detailBackdrop').hidden=true; }
$('detailClose').onclick=closeDetail;
$('detailBackdrop').addEventListener('click',e=>{ if(e.target===$('detailBackdrop')) closeDetail(); });
document.addEventListener('keydown',e=>{ if(e.key==='Escape'&&detailId) closeDetail(); });
document.querySelectorAll('#detailTabs button').forEach(b=>b.onclick=()=>{
  detailTab=b.dataset.tab;
  document.querySelectorAll('#detailTabs button').forEach(x=>x.classList.toggle('active',x===b));
  const j=lastJobs.find(x=>x.id===detailId); if(j) renderDetail(j);
});
$('detailMore').onclick=()=>{ detailMore=!detailMore;
  const j=lastJobs.find(x=>x.id===detailId); if(j) renderDetail(j); };
$('detailPause').onclick=async()=>{ const j=lastJobs.find(x=>x.id===detailId); if(!j) return;
  try{ if(j.status==='downloading'||j.status==='queued'||j.status==='scheduled')
      await invoke('pause_download',{id:j.id});
    else await invoke('resume_download',{id:j.id,force:false});
  }catch(e){ $('msg').textContent=String(e); }
  tick(); };
$('detailCancel').onclick=async()=>{ const j=lastJobs.find(x=>x.id===detailId); if(!j) return;
  if(!confirm(T[lang].confirmRemove)) return;
  try{ await invoke('remove_download',{id:j.id,deleteFile:false}); closeDetail(); }
  catch(e){ $('msg').textContent=String(e); }
  tick(); };
function renderDetail(j){ const t=T[lang];
  const pct=j.total?Math.min(100,j.done_bytes/j.total*100):(j.status==='done'?100:null);
  $('detailTitle').textContent=(pct==null?'':Math.floor(pct)+'% ')+j.filename;
  const fill=$('detailBarFill');
  fill.className=pct==null?'indet':''; fill.style.width=pct==null?'':pct+'%';
  $('detailMore').textContent=detailMore?t.hideDetails:t.showDetails;
  $('detailPause').textContent=(j.status==='downloading'||j.status==='queued'||j.status==='scheduled')
    ?t.pause:t.resume;
  $('detailPause').disabled=j.status==='done';
  const resumeCap=j.torrent?t.yes:(j.engine==='aria2c'||j.engine==='curl'?t.yes:t.unknown);
  let rows='';
  const row=(k,v)=>'<div class="d-row"><span>'+k+'</span><b></b></div>';
  if(detailTab==='speed'){
    $('detailBody').innerHTML='<p class="d-note"></p>';
    $('detailBody').querySelector('.d-note').textContent=t.speedNote(j.speed_limit_kbps);
    return;
  }
  if(detailTab==='completion'){
    $('detailBody').innerHTML='<p class="d-note"></p>';
    $('detailBody').querySelector('.d-note').textContent=
      t.completionNote(settings.notifyDone,!!shaByKey[j.path]);
    return;
  }
  const data=[[t.dUrl,j.url],[t.dStatus,t.st[j.status]||j.status],
    [t.dSize,j.total?fmtSize(j.total):t.unknown],
    [t.dDownloaded,fmtSize(j.done_bytes)+(pct==null?'':' ('+pct.toFixed(2)+' %)')],
    [t.dRate,fmtRate(j.speed_kbps)],[t.dLeft,etaText(j)],[t.dResume,resumeCap]];
  if(detailMore){
    data.push([t.dEngine,j.engine+(j.torrent?' · torrent':'')],
      [t.dConnections,(j.active_connections||0)+' / '+(j.peers||0)],
      [t.dCategory,t.filters[categoryOf(j)]||categoryOf(j)],
      [t.dPath,j.dir]);
    if(j.error) data.push(['Error',j.error]);
  }
  $('detailBody').innerHTML=data.map(([k])=>row(k)).join('');
  $('detailBody').querySelectorAll('.d-row b').forEach((el,i)=>el.textContent=data[i][1]);
}

/* ---- v11: clipboard recognition + browser bridge/protocol intake ---- */
const recentAutoAdded=new Map(); // url -> timestamp, duplicate guard
function recentlyAutoAdded(url){
  const now=Date.now();
  for(const [u,at] of recentAutoAdded) if(now-at>120000) recentAutoAdded.delete(u);
  return recentAutoAdded.has(url);
}
async function addUrls(urls,opts){
  opts=opts||{}; const t=T[lang]; saveSettings();
  const mode=opts.mode||$('mode').value;
  const bad=urls.filter(u=>!validateUrl(u,mode));
  if(bad.length){ $('msg').textContent=t.badUrl(bad[0]); return {added:0,errors:[t.badUrl(bad[0])]}; }
  const sha=(opts.sha||'').trim().toLowerCase();
  let added=0; const errors=[];
  BuffloProgress.start('add',bpL('Adding downloads','다운로드 추가 중'),filenameFromUrl(urls[0]),
    {done:0,total:urls.length});
  for(let i=0;i<urls.length;i++){ const url=urls[i];
    BuffloProgress.update('add',bpL('Adding downloads','다운로드 추가 중'),filenameFromUrl(url),
      {done:i,total:urls.length});
    try{ const job=await invoke('add_download',{url,dir:$('dir').value,
        filename:opts.filename||'',
        mode,engine:mode==='video'?'auto':$('engine').value,
        speedLimitKbps:settings.speedLimit,connections:settings.connections,
        retries:settings.retries,format:$('format').value,
        subtitles:$('subtitles').checked,playlist:$('playlist').checked,
        maxActive:settings.maxActive,categoryFolder:settings.categoryFolder,
        scheduledAt:opts.scheduledAt||0,
        referer:opts.referer||null,userAgent:opts.userAgent||null,cookie:opts.cookie||null});
      if(sha&&/^[0-9a-f]{64}$/.test(sha)){ shaByKey[job.path]=sha;
        localStorage.setItem('bdm-sha',JSON.stringify(shaByKey)); }
      added++;
    }catch(e){ errors.push(String(e)); }
  }
  if(errors.length) BuffloProgress.error('add',bpL('Add downloads · Failed','다운로드 추가 · 실패'),
    errors.join('\n'),{done:added,total:urls.length});
  else BuffloProgress.done('add',bpL('Downloads added','다운로드 추가 완료'),t.added,
    {done:added,total:urls.length});
  tick();
  return {added,errors};
}
async function handleClipboardUrls(urls){
  if(!settings.clipboardWatch||!urls||!urls.length) return;
  const t=T[lang];
  const fresh=urls.filter(u=>validateUrl(u,'file')||validateUrl(u,'video'));
  if(!fresh.length) return;
  if(settings.clipboardAutoAdd){
    const auto=[],fill=[];
    for(const u of fresh){
      if(recentlyAutoAdded(u)) continue;
      if(isDirectDownloadUrl(u)) auto.push({url:u,mode:'file'});
      else if(settings.mode==='video'&&validateUrl(u,'video')) auto.push({url:u,mode:'video'});
      else fill.push(u);
    }
    let added=0;
    for(const item of auto){
      recentAutoAdded.set(item.url,Date.now());
      const r=await addUrls([item.url],{mode:item.mode});
      added+=r.added;
    }
    if(added) $('msg').textContent=t.clipAutoAdded(added);
    if(fill.length){
      const box=fill.filter(u=>!$('url').value.includes(u));
      if(box.length){ $('url').value=($('url').value?$('url').value+'\n':'')+box.join('\n');
        $('msg').textContent=t.clipFound; updatePreview(); }
    }
    return;
  }
  const box=fresh.filter(u=>!$('url').value.includes(u));
  if(box.length){ $('url').value=($('url').value?$('url').value+'\n':'')+box.join('\n');
    $('msg').textContent=t.clipFound; updatePreview(); }
}
async function pollClipboardNative(){
  const urls=await invoke('take_clipboard_urls').catch(()=>[]);
  if(urls&&urls.length) await handleClipboardUrls(urls);
}
// navigator.clipboard fallback (focused window only) when no native
// wl-paste/xclip backend is available.
setInterval(async()=>{
  if(!$('clipboardWatch').checked) return;
  if(toolsState&&toolsState.clipboard_available) return;
  try{ const text=(await navigator.clipboard.readText()||'').trim();
    if(text&&text!==lastClip){ lastClip=text;
      await handleClipboardUrls(extractUrlsFromText(text)); }
  }catch(e){}
},3000);
async function handleBrowserRequests(reqs){
  if(!reqs||!reqs.length) return;
  let added=0; const errors=[];
  for(const r of reqs){
    if(!r||!r.url||recentlyAutoAdded(r.url)) continue;
    recentAutoAdded.set(r.url,Date.now());
    const pageLike=['page','tab'].includes(r.source||'');
    const mode=(pageLike&&settings.mode==='video'&&!isDirectDownloadUrl(r.url))?'video':'file';
    const res=await addUrls([r.url],{mode,filename:r.filename||'',
      referer:r.referer||'',userAgent:r.user_agent||r.userAgent||'',cookie:r.cookie||''});
    added+=res.added; errors.push(...res.errors);
  }
  if(added) $('msg').textContent=T[lang].browserAdded(added);
  else if(errors.length) $('msg').textContent=errors.join(' · ');
}
async function pollBrowserRequests(){
  const reqs=await invoke('take_browser_requests').catch(()=>[]);
  if(reqs&&reqs.length) await handleBrowserRequests(reqs);
}
/* ---- v12: autostart + tray status (backend is the source of truth) ---- */
async function refreshStartTray(){
  const t=T[lang];
  try{
    const [behavior,auto,tray]=await Promise.all([
      invoke('get_window_behavior'),invoke('autostart_status'),
      invoke('tray_status')]);
    settings.autostart=!!auto.enabled;
    settings.startMinimized=!!behavior.start_minimized;
    settings.closeToTray=!!behavior.close_to_tray;
    settings.minimizeToTray=!!behavior.minimize_to_tray;
    $('autostart').checked=settings.autostart;
    $('startMinimized').checked=settings.startMinimized;
    $('closeToTray').checked=settings.closeToTray;
    $('minimizeToTray').checked=settings.minimizeToTray;
    localStorage.setItem('bdm-settings',JSON.stringify(settings));
    const chip=$('startTrayStatus');
    chip.textContent=t.startTrayStatus(auto.enabled,tray.available);
    chip.title=(auto.path||'')+(tray.error?' · '+tray.error:'');
    chip.classList.toggle('ok',!!tray.available);
    chip.classList.toggle('warn',!tray.available);
  }catch(e){ /* backend not ready yet; local settings stay as-is */ }
}
async function refreshBridgeInfo(){
  const info=await invoke('bridge_info').catch(()=>null);
  if(!info) return;
  $('bridgeToken').value=info.token||'';
  const on=info.enabled&&info.running;
  $('bridgeStatus').textContent=(on?T[lang].bridgeOn:T[lang].bridgeOff)+' · 127.0.0.1:'+info.port+(info.token_age_days>90?' · 토큰 '+info.token_age_days+'일 — 회전 권장':'');
  $('bridgeStatus').classList.toggle('ok',!!on);
  $('bridgeStatus').classList.toggle('warn',!on);
}
$('bridgeCopyBtn').onclick=async()=>{
  const token=$('bridgeToken').value;
  try{ await navigator.clipboard.writeText(token); $('msg').textContent=T[lang].copied; }
  catch(e){ $('bridgeToken').select(); document.execCommand('copy');
    $('msg').textContent=T[lang].copied; }
};
$('bridgeRegenBtn').onclick=async()=>{
  if(!confirm(T[lang].regenConfirm)) return;
  try{ await invoke('bridge_regenerate_token'); await refreshBridgeInfo(); }
  catch(e){ $('msg').textContent=String(e); }
};
try{
  const listenEv=(event,handler)=>window.__TAURI_INTERNALS__.invoke('plugin:event|listen',
    {event,target:{kind:'Any'},handler:window.__TAURI_INTERNALS__.transformCallback(handler)});
  listenEv('clipboard-url',()=>{ pollClipboardNative(); });
  listenEv('browser-request',()=>{ pollBrowserRequests(); });
}catch(e){}
async function add(){ const urls=parseUrls($('url').value);
  if(!urls.length){ $('url').focus(); return; }
  const r=await addUrls(urls,{
    filename:urls.length===1?$('filename').value.trim():'',
    sha:$('sha256').value,
    scheduledAt:$('scheduleAt').value?Math.floor(new Date($('scheduleAt').value).getTime()/1000):0});
  if(r.added){ $('url').value=''; $('filename').value=''; $('sha256').value='';
    $('scheduleAt').value=''; updatePreview(); }
  $('msg').textContent=r.errors.length?r.errors.join(' · '):(r.added?T[lang].added:'');
}
$('addBtn').onclick=add;
$('url').addEventListener('keydown',e=>{ if(e.key==='Enter'&&(e.ctrlKey||e.metaKey)) add(); });
$('openDirBtn').onclick=()=>invoke('open_path',{path:$('dir').value||'~/Downloads'});
$('browseDirBtn').onclick=async()=>{ try{ const picked=await invoke('pick_folder',{current:$('dir').value});
  if(picked){ $('dir').value=picked; saveSettings(); updatePreview(); }
}catch(e){ $('msg').textContent=String(e); } };
$('clearDoneBtn').onclick=async()=>{ const _jobs=await invoke('list_downloads').catch(()=>[]); const _done=_jobs.filter(j=>j.status==='done'); if(!confirm(T[lang].confirmClear+'\n\n'+_done.slice(0,20).map(j=>j.filename).join('\n')+(_done.length>20?'\n… +'+(_done.length-20):''))) return;
  const jobs=await invoke('list_downloads').catch(()=>[]);
  const doneJobs=jobs.filter(j=>j.status==='done');
  BuffloProgress.start('clear',bpL('Clearing completed','완료 항목 지우는 중'),'',
    {done:0,total:doneJobs.length});
  let cleared=0; const errors=[];
  for(const j of doneJobs){
    BuffloProgress.update('clear',bpL('Clearing completed','완료 항목 지우는 중'),j.filename,
      {done:cleared,total:doneJobs.length});
    try{ await invoke('remove_download',{id:j.id,deleteFile:false}); cleared++; }
    catch(e){ errors.push(j.filename+': '+String(e)); }
  }
  if(errors.length) BuffloProgress.error('clear',bpL('Clear completed · Failed','완료 항목 지우기 · 실패'),
    errors.join('\n'),{done:cleared,total:doneJobs.length});
  else BuffloProgress.done('clear',bpL('Clear completed · Done','완료 항목 지우기 · 완료'),'',
    {done:cleared,total:doneJobs.length});
  tick(); };
function fmtEta(j,t){ if(j.status!=='downloading'||!j.speed_kbps||!j.total||j.mode==='video') return '';
  const sec=(j.total-j.done_bytes)/1024/j.speed_kbps;
  return ' · '+t.left+' '+(sec>3600?(sec/3600).toFixed(1)+'h':sec>60?Math.ceil(sec/60)+'m':Math.ceil(sec)+'s'); }
function persistQueue(jobs){
  const slim=jobs.map(j=>({url:j.url,dir:j.dir,filename:j.mode==='file'?j.filename:'',
    mode:j.mode,engine:j.engine,speedLimitKbps:j.speed_limit_kbps,connections:j.connections,
    retries:j.retries,format:j.format,subtitles:j.subtitles,playlist:j.playlist,
    status:j.status,total:j.mode==='file'?j.total:0,createdAt:j.created_at,
    scheduledAt:j.scheduled_at||0,etag:j.etag||'',lastModified:j.last_modified||''}));
  const text=JSON.stringify(slim);
  if(text!==lastSaved){ lastSaved=text; localStorage.setItem('bdm-queue',text); }
}
async function verifySha(j,el,manual){ const t=T[lang];
  const expected=shaByKey[j.path];
  if(!expected){ el.textContent=t.shaNone;
    if(manual) BuffloProgress.error('sha',bpL('Verify SHA-256 · Failed','SHA-256 검증 · 실패'),t.shaNone);
    return; }
  if(manual) BuffloProgress.start('sha',bpL('Verifying SHA-256','SHA-256 검증 중'),j.filename,
    {countText:fmtSize(j.done_bytes)});
  try{ const hash=await invoke('sha256_file',{path:j.path});
    el.textContent=(hash===expected?t.shaOk:t.shaBad)+' · '+hash.slice(0,16)+'…';
    if(manual){ if(hash===expected) BuffloProgress.done('sha',bpL('Verify SHA-256 · Done','SHA-256 검증 · 완료'),el.textContent);
      else BuffloProgress.error('sha',bpL('Verify SHA-256 · Failed','SHA-256 검증 · 실패'),el.textContent); }
  }catch(e){ el.textContent=String(e);
    if(manual) BuffloProgress.error('sha',bpL('Verify SHA-256 · Failed','SHA-256 검증 · 실패'),String(e)); } }
const speedHist={}, prevStatus={};
async function tick(){ const t=T[lang];
  const jobs=await invoke('list_downloads').catch(()=>[]);
  const justDone=[], justFailed=[];
  for(const j of jobs){
    if(prevStatus[j.id]&&prevStatus[j.id]!=='done'&&j.status==='done'){
      justDone.push(j);
      if(settings.notifyDone) invoke('notify_done',{title:j.filename}).catch(()=>{});
    }
    if(prevStatus[j.id]&&prevStatus[j.id]!=='error'&&j.status==='error') justFailed.push(j);
    prevStatus[j.id]=j.status;
    if(j.status==='downloading'){ (speedHist[j.id]=speedHist[j.id]||[]).push(j.speed_kbps||0);
      if(speedHist[j.id].length>60) speedHist[j.id].shift(); }
  }
  // 공통 규격: 완료/실패 알림 + 진행 중이면 전체 상태창(실제 바이트 기준 %,
  // 전체 크기를 모르는 작업이 섞이면 가짜 % 없이 indeterminate+개수)
  if(justFailed.length) BuffloProgress.error('downloads',
    bpL('Download failed','다운로드 실패'),
    justFailed.map(j=>j.filename+(j.error?' · '+j.error:'')).join('\n')
      +(justDone.length?'\n'+bpL('Done: ','완료: ')+justDone.map(j=>j.filename).join(', '):''));
  else if(justDone.length) BuffloProgress.done('downloads',
    bpL('Download complete','다운로드 완료'),
    justDone.map(j=>j.filename+' · '+j.path).join('\n'),
    {done:justDone.length,total:justDone.length});
  else {
    const active=jobs.filter(j=>j.status==='downloading'||j.status==='queued');
    if(active.length){
      const known=active.every(j=>j.mode!=='video'&&j.total>0);
      const cur=active.find(j=>j.status==='downloading')||active[0];
      BuffloProgress.update('downloads',bpL('Downloading','다운로드 중'),
        cur.filename+(active.length>1?' · +'+(active.length-1):''),
        known?{done:active.reduce((a,j)=>a+j.done_bytes,0),
               total:active.reduce((a,j)=>a+j.total,0),
               countText:fmtSize(active.reduce((a,j)=>a+j.done_bytes,0))+' / '
                 +fmtSize(active.reduce((a,j)=>a+j.total,0))+' · '+active.length}
             :{countText:active.length+' '+bpL('active','진행 중')
                 +' · '+fmtSize(active.reduce((a,j)=>a+(j.done_bytes||0),0))});
    }
  }
  lastJobs=jobs;
  const totalKbps=jobs.filter(j=>j.status==='downloading').reduce((a,j)=>a+(j.speed_kbps||0),0);
  $('chipActive').textContent=t.chipActive(jobs.filter(j=>j.status==='downloading').length);
  $('chipSpeed').textContent=t.chipSpeed(totalKbps>1024?(totalKbps/1024).toFixed(1)+' MB/s':totalKbps.toFixed(0)+' KB/s');
  document.querySelectorAll('#sideFilters .side-filter').forEach((b,i)=>{
    const o=$('filter').options[i]; if(o) b.querySelector('.side-count').textContent=sideCount(o.value);
  });
  if(detailId){ const dj=jobs.find(j=>j.id===detailId); if(dj) renderDetail(dj); else closeDetail(); }
  $('listTitle').textContent=t.list+(totalKbps?' · '+t.totalSpeed+' '
    +(totalKbps>1024?(totalKbps/1024).toFixed(1)+' MB/s':totalKbps.toFixed(0)+' KB/s'):'');
  persistQueue(jobs);
  const q=($('search').value||'').toLowerCase(), f=$('filter').value;
  const shown=jobs.filter(j=>{
    if(q&&!(j.filename+' '+j.url+' '+j.path).toLowerCase().includes(q)) return false;
    if(f==='all') return true;
    if(f==='active') return j.status==='downloading'||j.status==='queued';
    if(f==='done'||f==='error'||f==='scheduled') return j.status===f;
    return categoryOf(j)===f;
  });
  $('empty').hidden=jobs.length>0; const list=$('list');
  const _old={}; list.querySelectorAll('.card[data-id]').forEach(el=>_old[el.dataset.id]=el);
  list.innerHTML='';
  const _shown=shown.slice().reverse().slice(0,200);
  for(const j of _shown){ const _sig=[j.status,j.done_bytes,j.total,Math.round(j.speed_kbps||0),j.error,j.filename,lang].join('|');
    const _prev=_old[j.id];
    if(_prev&&_prev.dataset.sig===_sig){ list.appendChild(_prev); continue; }
    const d=document.createElement('section'); d.className='card'; d.dataset.id=j.id; d.dataset.sig=_sig;
    const head=document.createElement('div'); head.className='card-head';
    const b=document.createElement('button'); b.className='job-name'; b.title=t.details;
    b.innerHTML=svgIcon(categoryOf(j),'small')+'<span></span>';
    b.querySelector('span').textContent=j.filename;
    b.onclick=()=>openDetail(j.id);
    const st=document.createElement('span'); st.className='status-pill st-'+j.status;
    st.textContent=t.st[j.status]||j.status;
    head.append(b,st);
    const pct=j.total?Math.min(100,j.done_bytes/j.total*100):(j.status==='done'?100:null);
    const bar=document.createElement('div'); bar.className='bar'; bar.style.marginTop='8px';
    bar.innerHTML=pct==null
      ?'<i class="indet"></i>'
      :'<i style="width:'+pct+'%"></i>';
    const meta=document.createElement('div'); meta.className='card-meta muted';
    const badges=[j.engine];
    if(j.engine==='aria2c'&&!j.torrent) badges.push(t.connBadge(j.active_connections||j.connections||1));
    if(j.torrent){ badges.push(t.connBadge(j.active_connections||0));
      if(j.peers) badges.push(t.peerBadge(j.peers)); }
    meta.innerHTML='<span class="meta-size"></span><span class="meta-rate"></span>'
      +'<span class="meta-date"></span><span class="badges"></span><span class="meta-path"></span>';
    meta.querySelector('.meta-size').textContent=(j.mode==='video'&&j.total===100
        ?pct.toFixed(0)+'%'
        :fmtSize(j.done_bytes)+(j.total?' / '+fmtSize(j.total)+' ('+pct.toFixed(0)+'%)':''));
    meta.querySelector('.meta-rate').textContent=(j.speed_kbps
        ?(j.speed_kbps>1024?(j.speed_kbps/1024).toFixed(1)+' MB/s':j.speed_kbps.toFixed(0)+' KB/s'):'')
      +fmtEta(j,t);
    meta.querySelector('.meta-date').textContent=j.created_at
      ?new Date(j.created_at*1000).toLocaleDateString():'';
    meta.querySelector('.badges').innerHTML=badges.map(x=>'<span class="badge"></span>').join('');
    meta.querySelectorAll('.badge').forEach((el,i)=>el.textContent=badges[i]);
    meta.querySelector('.meta-path').textContent=(j.status==='scheduled'&&j.scheduled_at
        ?new Date(j.scheduled_at*1000).toLocaleString()+' · ':'')
      +j.path+(j.error?' · '+j.error:'');
    const hist=speedHist[j.id]||[];
    if(hist.length>1){ const cv=document.createElement('canvas');
      cv.width=160; cv.height=28; cv.style.display='block'; cv.style.marginTop='4px';
      const cx=cv.getContext('2d'); const max=Math.max(...hist,1);
      cx.strokeStyle=getComputedStyle(document.documentElement).getPropertyValue('--accent').trim()||'#b07d3c'; cx.lineWidth=2; cx.beginPath();
      hist.forEach((v,i)=>{ const x=i/(hist.length-1)*158+1, y=26-(v/max)*24;
        i?cx.lineTo(x,y):cx.moveTo(x,y); });
      cx.stroke(); meta.appendChild(cv); }
    const shaLine=document.createElement('div'); shaLine.className='muted';
    if(shaByKey[j.path]&&j.status==='done') verifySha(j,shaLine);
    const row=document.createElement('div'); row.className='row'; row.style.marginTop='8px';
    const mk=(label,fn)=>{const btn=document.createElement('button');btn.className='ghost';
      btn.textContent=label;btn.onclick=fn;row.appendChild(btn);};
    if(j.status==='downloading'||j.status==='queued'||j.status==='scheduled')
      mk(t.pause,async()=>{ try{ await invoke('pause_download',{id:j.id}); }
        catch(e){ $('msg').textContent=String(e);
          BuffloProgress.error('job',bpL('Pause · Failed','일시정지 · 실패'),j.filename+'\n'+String(e)); } tick(); });
    if(j.status==='paused'||j.status==='error')
      mk(t.resume,async()=>{ try{ await invoke('resume_download',{id:j.id,force:false}); }
        catch(e){ if(String(e).startsWith('CHANGED:')&&confirm(t.changed)){
            await invoke('resume_download',{id:j.id,force:true}).catch(err=>{$('msg').textContent=String(err);});
          } else $('msg').textContent=String(e); } tick(); });
    mk(t.details,()=>openDetail(j.id));
    mk(t.openFolder,()=>invoke('open_path',{path:j.dir}));   // folder only, never the file
    mk(t.copyPath,async()=>{ try{ await navigator.clipboard.writeText(j.path);
      $('msg').textContent=t.copied+' '+j.path; }catch(e){} });
    if(j.status==='done'&&j.mode==='file') mk(t.verify,()=>verifySha(j,shaLine,true));
    mk(t.remove,async()=>{ if(confirm(t.confirmRemove)){
      try{ await invoke('remove_download',{id:j.id,deleteFile:false}); }
      catch(e){ $('msg').textContent=String(e);
        BuffloProgress.error('job',bpL('Remove · Failed','제거 · 실패'),j.filename+'\n'+String(e)); } tick(); } });
    if(j.status!=='downloading') mk(t.deleteFile,async()=>{
      if(confirm(t.confirmDelete(j.filename,fmtSize(j.done_bytes)))){
        BuffloProgress.start('deleteFile',bpL('Deleting file','파일 삭제 중'),j.filename,
          {countText:fmtSize(j.done_bytes)});
        try{ await invoke('remove_download',{id:j.id,deleteFile:true});
          BuffloProgress.done('deleteFile',bpL('Delete file · Done','파일 삭제 · 완료'),j.filename);
        }catch(e){ $('msg').textContent=String(e);
          BuffloProgress.error('deleteFile',bpL('Delete file · Failed','파일 삭제 · 실패'),String(e)); }
        tick(); } });
    d.append(head,bar,meta,shaLine,row); list.appendChild(d); } }
/* 설정 복원 적용 (advanced.js가 호출): localStorage에 복원된 값을
   화면과 백엔드에 바로 반영한다. 재시작해도 같은 값이 유지된다. */
window.__omaApplyRestoredMain=async()=>{
  const restored=load('bdm-settings',{});
  if(restored&&typeof restored==='object'&&!Array.isArray(restored))
    Object.assign(settings,restored);
  $('dir').value=localStorage.getItem('bdm-dir')||$('dir').value;
  $('mode').value=settings.mode; $('format').value=settings.format;
  $('engine').value=settings.engine; $('connections').value=settings.connections;
  $('speedLimit').value=settings.speedLimit; $('retries').value=settings.retries;
  $('maxActive').value=settings.maxActive;
  $('categoryFolder').checked=!!settings.categoryFolder;
  $('clipboardWatch').checked=!!settings.clipboardWatch;
  $('clipboardAutoAdd').checked=!!settings.clipboardAutoAdd;
  $('bridgeEnabled').checked=settings.bridgeEnabled!==false;
  $('notifyDone').checked=settings.notifyDone!==false;
  $('autostart').checked=!!settings.autostart;
  $('startMinimized').checked=!!settings.startMinimized;
  $('closeToTray').checked=!!settings.closeToTray;
  $('minimizeToTray').checked=!!settings.minimizeToTray;
  const theme=localStorage.getItem('bdm-theme');
  if(theme){ document.documentElement.dataset.theme=theme; $('theme').value=theme; }
  const restoredLang=localStorage.getItem('bdm-lang');
  if(restoredLang==='ko'||restoredLang==='en') lang=restoredLang;
  saveSettings(); updateMode(); updatePreview(); applyLang();
  invoke('set_max_active',{maxActive:settings.maxActive}).catch(()=>{});
  invoke('set_clipboard_watch',{enabled:!!settings.clipboardWatch}).catch(()=>{});
  invoke('set_bridge_enabled',{enabled:settings.bridgeEnabled!==false})
    .then(()=>refreshBridgeInfo()).catch(()=>{});
  try{
    await invoke('set_window_behavior',{closeToTray:settings.closeToTray,
      minimizeToTray:settings.minimizeToTray,
      startMinimized:settings.startMinimized});
    await invoke('set_autostart',{enabled:!!settings.autostart,
      startMinimized:settings.startMinimized});
  }catch(e){ $('msg').textContent=String(e); }
  refreshStartTray(); tick();
};
(async()=>{
  if(!$('dir').value) $('dir').value=await invoke('default_dir').catch(()=>'');
  // Restore remembered queue as paused/done/error — nothing auto-starts.
  const remembered=load('bdm-queue',[]);
  if(remembered.length) BuffloProgress.start('restore',
    bpL('Restoring queue','대기열 복원 중'),'',{done:0,total:remembered.length});
  let restored=0; const restoreErrors=[];
  for(const j of remembered){
    BuffloProgress.update('restore',bpL('Restoring queue','대기열 복원 중'),
      j.filename||j.url,{done:restored,total:remembered.length});
    try{ await invoke('restore_job',{url:j.url,dir:j.dir,filename:j.filename||'',mode:j.mode||'file',
      engine:j.engine||'auto',speedLimitKbps:j.speedLimitKbps||0,connections:j.connections||16,
      retries:j.retries==null?3:j.retries,format:j.format||'best',
      subtitles:!!j.subtitles,playlist:!!j.playlist,status:j.status||'paused',
      total:j.total||0,createdAt:j.createdAt||0,scheduledAt:j.scheduledAt||0,
      etag:j.etag||'',lastModified:j.lastModified||''}); restored++; }
    catch(e){ restoreErrors.push(String(e)); }
  }
  if(remembered.length){
    if(restoreErrors.length) BuffloProgress.error('restore',
      bpL('Restore queue · Failed','대기열 복원 · 실패'),restoreErrors.join('\n'),
      {done:restored,total:remembered.length});
    else BuffloProgress.done('restore',bpL('Queue restored','대기열 복원 완료'),'',
      {done:restored,total:remembered.length});
  }
  applyLang(); (async function tickLoop(){ await tick();
    const active=(lastJobs||[]).some(j=>j.status==='downloading'||j.status==='queued');
    setTimeout(tickLoop, active?500:3000); })();
  invoke('set_clipboard_watch',{enabled:!!settings.clipboardWatch}).catch(()=>{});
  invoke('set_bridge_enabled',{enabled:settings.bridgeEnabled!==false})
    .then(()=>refreshBridgeInfo()).catch(()=>{});
  pollBrowserRequests(); pollClipboardNative();
  setInterval(()=>{ pollBrowserRequests(); pollClipboardNative(); },5000); // event-driven; slow fallback
})();
