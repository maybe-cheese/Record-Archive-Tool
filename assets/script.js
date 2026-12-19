let rawData = [];
let filteredData = [];
let renderedCount = 0;
const PAGE_SIZE = 50;
let searchMode = 'AND';
// SQLite is authoritative; standalone HTML uses an explicit read-only snapshot.
const managedArchive = location.protocol === 'http:' && location.hostname === '127.0.0.1' && /^\/s\/[a-f0-9]{32}\/$/.test(location.pathname);
let favoriteNames = new Set();
let favoriteVisible = managedArchive;
const THEME_KEY = "record-archive-tool-theme";

function applyTheme(theme) {
    const resolved = theme === 'dark' ? 'dark' : 'light';
    document.documentElement.dataset.theme = resolved;
    const button = document.getElementById('themeToggle');
    if (!button) return;
    const dark = resolved === 'dark';
    button.textContent = dark ? '라이트 모드' : '다크 모드';
    button.setAttribute('aria-pressed', String(dark));
}

function loadStoredTheme() {
    try { return localStorage.getItem(THEME_KEY) || 'light'; }
    catch (_) { return 'light'; }
}

async function themeRequest(change) {
    if (!managedArchive) return {dark_mode: loadStoredTheme() === 'dark'};
    const options = { headers: {'X-Archive-Client': '1'}, cache: 'no-store', signal: AbortSignal.timeout(8000) };
    if (change) { options.method = 'POST'; options.headers['Content-Type'] = 'application/json'; options.body = JSON.stringify(change); }
    const response = await fetch(new URL('api/theme', location.href), options);
    if (!response.ok) throw new Error(`테마 저장 오류 (${response.status})`);
    const data = await response.json();
    if (typeof data.dark_mode !== 'boolean') throw new Error('테마 응답 형식 오류');
    return data;
}

async function initTheme() {
    const stored = loadStoredTheme();
    applyTheme(stored);
    if (!managedArchive) return;
    try {
        const data = await themeRequest();
        const next = data && data.dark_mode ? 'dark' : 'light';
        applyTheme(next);
        try { localStorage.setItem(THEME_KEY, next); } catch (_) {}
    } catch (_) { document.getElementById('themeToggle').title = '저장된 테마를 불러오지 못했습니다.'; }
}

let favoriteReady = false;
let favoriteBusy = false;
let favoriteMode = '';
let favoriteRevision = 0, favoriteReading = false;
function favoriteMessage(message, error = false) {
    const node = document.getElementById('favoriteStatus');
    node.textContent = message;
    node.classList.toggle('favorite-error', error);
}
async function favoriteRequest(change, exportSnapshot = false) {
    const options = { headers: {'X-Archive-Client': '1'}, cache: 'no-store', signal: AbortSignal.timeout(exportSnapshot ? 30000 : 8000) };
    if (change || exportSnapshot) { options.method = 'POST'; options.headers['Content-Type'] = 'application/json'; options.body = JSON.stringify(change || {}); }
    const response = await fetch(exportSnapshot ? new URL('api/favorites/export', location.href) : new URL('api/favorites', location.href), options);
    if (!response.ok) throw new Error(`서버 오류 (${response.status})`);
    const data = await response.json();
    if (!Array.isArray(data.names) || !data.names.every(n => typeof n === 'string')) throw new Error('응답 형식 오류');
    return new Set(data.names);
}
function updateFavoriteControls() {
    const select = document.getElementById('favoriteFilter');
    select.replaceChildren(new Option('전체 스트리머', ''), new Option(`즐겨찾기 전체 (${favoriteNames.size})`, '*'));
    for (const name of Array.from(favoriteNames).sort((a,b)=>a.localeCompare(b,'ko'))) select.add(new Option(name, 'actor:' + name));
    if (favoriteMode.startsWith('actor:') && !favoriteNames.has(favoriteMode.slice(6))) favoriteMode = '*';
    select.value = favoriteMode;
    select.disabled = !favoriteReady || favoriteBusy;
    document.getElementById('favoriteSave').disabled = !managedArchive || favoriteBusy;
    document.querySelectorAll('.favorite-star').forEach(btn => {
        const selected = favoriteNames.has(btn.dataset.actor);
        btn.textContent = selected ? '★' : '☆';
        btn.classList.toggle('selected', selected);
        btn.setAttribute('aria-pressed', String(selected));
        btn.title = managedArchive ? (selected ? '즐겨찾기 해제' : '즐겨찾기 등록') : '읽기 전용';
        btn.disabled = !managedArchive || !favoriteReady || favoriteBusy;
    });
}
async function syncFavorites(change, initial = false, exportSnapshot = false) {
    if (!managedArchive || favoriteBusy) return;
    favoriteRevision++;
    favoriteBusy = true; updateFavoriteControls();
    favoriteMessage(exportSnapshot ? 'HTML 저장 중...' : '');
    try {
        favoriteNames = await favoriteRequest(change, exportSnapshot);
        favoriteReady = true;
        favoriteMessage(exportSnapshot ? 'HTML 저장 완료' : '');
        if (exportSnapshot) {
            const revision = favoriteRevision;
            setTimeout(() => { if (revision === favoriteRevision && document.getElementById('favoriteStatus').textContent === 'HTML 저장 완료') favoriteMessage(''); }, 3000);
        }
    } catch (error) {
        if (!exportSnapshot) favoriteReady = false;
        favoriteMessage(exportSnapshot ? 'HTML 저장 실패 · 파일 변경 및 쓰기 권한을 확인하세요.' : '연결/저장 실패 · GUI를 확인하세요.', true);
    } finally {
        favoriteBusy = false; updateFavoriteControls();
        if (!initial && favoriteMode) triggerSearch();
    }
}
// Event-driven reads must never overwrite the result of a newer manual write.
async function refreshFavorites() {
    if (!managedArchive || document.hidden || favoriteBusy || favoriteReading) return;
    favoriteReading = true;
    const revision = favoriteRevision;
    try {
        const names = await favoriteRequest();
        if (revision !== favoriteRevision || favoriteBusy) return;
        const changed = !favoriteReady || names.size !== favoriteNames.size || [...names].some(name => !favoriteNames.has(name));
        if (changed) {
            favoriteNames = names;
            favoriteReady = true;
            if (document.getElementById('favoriteStatus').textContent.startsWith('연결')) favoriteMessage('');
            updateFavoriteControls();
            if (favoriteMode) triggerSearch();
        }
    } catch (_) {
        if (revision === favoriteRevision && !favoriteBusy && favoriteReady) {
            favoriteReady = false;
            favoriteMessage('연결 실패 · GUI를 확인하세요.', true);
            updateFavoriteControls();
        }
    } finally { favoriteReading = false; }
}
function initFavorites() {
    if (!managedArchive) {
        try {
            const names = JSON.parse(document.getElementById('favorite-snapshot').textContent);
            if (!Array.isArray(names) || !names.every(n => typeof n === 'string')) throw new Error('snapshot');
            favoriteNames = new Set(names);
            favoriteVisible = favoriteReady = true;
        } catch (_) { favoriteVisible = favoriteReady = false; }
    }
    document.getElementById('favoriteBar').classList.toggle('hidden', !favoriteVisible);
    document.getElementById('favoriteColumn').classList.toggle('hidden', !favoriteVisible);
    document.getElementById('archiveTable').classList.toggle('managed-table', favoriteVisible);
    document.getElementById('favoriteSave').classList.toggle('hidden', !managedArchive);
    document.getElementById('favoriteHint').textContent = managedArchive ? '저장 시 또는 프로그램 재실행 시 HTML의 즐겨찾기가 갱신됩니다.' : '읽기 전용';
    const filter = document.getElementById('favoriteFilter');
    filter.addEventListener('change', () => {favoriteMode = filter.value; triggerSearch();});
    if (!managedArchive) { updateFavoriteControls(); return Promise.resolve(); }
    document.getElementById('favoriteSave').addEventListener('click', () => syncFavorites(undefined, false, true));
    document.getElementById('tableBody').addEventListener('click', e => {
        const btn = e.target.closest('.favorite-star');
        if (btn && favoriteReady && !favoriteBusy) syncFavorites({name:btn.dataset.actor,selected:!favoriteNames.has(btn.dataset.actor)});
    });
    window.addEventListener('focus', () => refreshFavorites());
    document.addEventListener('visibilitychange', () => refreshFavorites());
    filter.addEventListener('pointerdown', () => refreshFavorites());
    filter.addEventListener('focus', () => refreshFavorites());
    return syncFavorites(undefined, true);
}
// History is link-open attempts, not playback/download completion. IDs never contain MEGA keys.
const rowIndices = new WeakMap();
const linkKeys = new Map();
const historyEntries = new Map();
let historyReady = false, historyLoading = false, historyPending = 0, historyFailed = false;
let historyRevision = 0;
function telegramKey(url) {
    if (typeof url !== 'string' || /[\s\x00-\x1f\x7f]/.test(url)) return null;
    const path = url.split(/[?#]/, 1)[0];
    const num = s => { const n = s.replace(/^0+/, ''); return n.length <= 32 && n ? n : null; };
    let m = /^https:\/\/t\.me\/c\/(\d+)\/(?:\d+\/)?(\d+)$/.exec(path);
    if (m) { const ch = num(m[1]), post = num(m[2]); return ch && post ? `telegram:private:${ch}:${post}` : null; }
    m = /^https:\/\/t\.me\/([A-Za-z0-9_]{1,64})\/(?:\d+\/)?(\d+)$/.exec(path);
    if (!m || /^(c|joinchat|login|proxy|share|addlist|boost|contact|invoice|giftcode|s)$/i.test(m[1])) return null;
    const post = num(m[2]); return post ? `telegram:public:${m[1].toLowerCase()}:${post}` : null;
}
function megaKey(url) {
    if (safeMega(url) === '#') return null;
    const rest = url.replace(/^https:\/\/mega(?:\.co)?\.nz\//, '');
    // Modern folder sublinks include a child after the fragment key.
    let m = /^folder\/([\w-]{1,64})#[\w-]+\/(file|folder)\/([\w-]{1,64})$/.exec(rest);
    if (m) return `mega:folder:${m[1]}:${m[2]}:${m[3]}`;
    m = /^(file|folder)\/([\w-]{1,64})(?:#[\w-]+)?$/.exec(rest);
    if (m) return `mega:${m[1]}:${m[2]}`;
    m = /^#(F)?!([\w-]{1,64})(?:![\w-]+)?$/.exec(rest);
    if (m) return `mega:${m[1]?'folder':'file'}:${m[2]}`;
    return null;
}
async function fallbackMegaKey(url) {
    if (safeMega(url) === '#' || !globalThis.crypto?.subtle) return null;
    try {
        const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(url));
        return 'mega:sha256:' + Array.from(new Uint8Array(digest), b => b.toString(16).padStart(2,'0')).join('');
    } catch (_) { return null; }
}
async function indexArchive() {
    const uncommon = new Set();
    rawData.forEach((item, i) => {
        rowIndices.set(item, i);
        if (!managedArchive) return;
        for (const link of item.lk || []) {
            if (!linkKeys.has(link.url)) {
                const key = megaKey(link.url);
                linkKeys.set(link.url, key);
                if (!key && safeMega(link.url) !== '#') uncommon.add(link.url);
            }
        }
        for (const link of item.tg || []) if (!linkKeys.has(link.url)) linkKeys.set(link.url, telegramKey(link.url));
    });
    if (!managedArchive) return;
    const batch = [];
    for (const url of uncommon) {
        batch.push(fallbackMegaKey(url).then(key => linkKeys.set(url,key)));
        if (batch.length === 256) { await Promise.all(batch); batch.length = 0; }
    }
    await Promise.all(batch);
}
function historyMessage(message, error = false) {
    for (const id of ['megaHistoryStatus','telegramHistoryStatus']) {
        const node = document.getElementById(id);
        node.textContent = error ? message : '';
        node.classList.toggle('hidden', !managedArchive || !error);
        node.classList.toggle('favorite-error', error);
    }
}
function validHistoryEntry(e) {
    return e && typeof e.key === 'string' && Number.isSafeInteger(e.count) && e.count > 0 && Number.isSafeInteger(e.first_open) && Number.isSafeInteger(e.last_open);
}
async function historyRequest(key, meta) {
    const options = {headers:{'X-Archive-Client':'1'},cache:'no-store',signal:AbortSignal.timeout(8000)};
    if (key) { options.method='POST'; options.headers['Content-Type']='application/json'; options.body=JSON.stringify(meta ? {key,meta} : {key}); if (new TextEncoder().encode(options.body).length > 8192) options.body=JSON.stringify({key,meta:{method:meta?.method || ''}}); options.keepalive=true; }
    const response = await fetch(new URL('api/history',location.href), options);
    if (!response.ok) throw new Error('서버 오류');
    return response.json();
}
function historyLinkLabel(key) {
    if (!key) return {label:'기록 미지원',title:'지원되지 않는 링크 식별 형식'};
    const e = historyEntries.get(key);
    if (!historyReady) return {label:'기록 미확인',title:'서버에서 기록을 확인하지 못했습니다.'};
    if (!e) return {label:'미열람',title:'링크 열기 기록 없음'};
    return {label:`열람 ${e.count}회`,title:`최초: ${new Date(e.first_open*1000).toLocaleString('ko-KR')}\n최근: ${new Date(e.last_open*1000).toLocaleString('ko-KR')}\n실제 시청 완료가 아닌 링크 열기 기록`};
}
function historyMetadata(item, link, method) {
    const clean = (value, limit) => Array.from(String(value || '').replace(/https?:\/\/[^\s]+/gi,'[링크 생략]').replace(/\x00/g,'')).slice(0,limit).join('');
    return {actor:clean(item.sw,150),title:clean(item.tt,500),broadcast_date:clean(item.dt,40),
        file_name:clean(link.name,200),file_type:clean(link.ext || (typeof link.name === 'string' ? (link.name.match(/\.([a-z0-9]{1,8})$/i)?.[1] || '').toUpperCase() : ''),30),file_size:clean(link.size,40),method};
}
function bindHistory(anchor, item, link, method) {
    if (!managedArchive) return;
    anchor.dataset.historyKey = linkKeys.get(link.url) || '';
    anchor.dataset.historyMeta = JSON.stringify(historyMetadata(item,link,method));
}
function historyCaption(link) {
    const node = document.createElement('span');
    node.className = 'link-history-caption';
    node.dataset.historyCaption = linkKeys.get(link.url) || '';
    const info = historyLinkLabel(node.dataset.historyCaption);
    node.textContent = info.label; node.title = info.title;
    return node;
}
function updateHistoryDisplay() {
    document.querySelectorAll('[data-history-caption]').forEach(node => {
        const info = historyLinkLabel(node.dataset.historyCaption);
        node.textContent = info.label; node.title = info.title;
    });
}
async function syncHistory() {
    if (!managedArchive || historyLoading || historyPending) return;
    historyLoading = true;
    const revision = historyRevision;
    try {
        const data = await historyRequest();
        if (revision !== historyRevision || historyPending) return;
        if (!Array.isArray(data.entries) || !data.entries.every(validHistoryEntry)) throw new Error('응답 형식 오류');
        // The DB snapshot is authoritative, including lower counts and missing keys.
        historyEntries.clear();
        for (const e of data.entries) historyEntries.set(e.key,e);
        historyReady = true;
        historyMessage(historyFailed ? '이전 기록 저장 실패 가능 · 현재 DB 조회 완료 (중복 방지를 위해 자동 재시도하지 않음)' : '',historyFailed);
    } catch (_) {
        if (revision !== historyRevision || historyPending) return;
        historyReady = false;
        historyMessage('열람 기록 조회 실패 · GUI 연결을 확인하세요.',true);
    } finally {
        historyLoading=false;
        updateHistoryDisplay();
        if (revision !== historyRevision && !historyPending) void syncHistory();
    }
}
async function recordHistory(key, meta) {
    if (!managedArchive) return;
    if (!key) { historyFailed=true; historyMessage('이 링크는 식별할 수 없어 기록되지 않았습니다.',true); return; }
    historyRevision++;
    historyPending++;
    try {
        const data = await historyRequest(key, meta);
        if (!validHistoryEntry(data.entry) || data.entry.key !== key) throw new Error('응답 형식 오류');
        // POST responses can arrive out of order or precede a GUI deletion. Re-read instead.
    } catch (_) {
        historyFailed=true;
        historyMessage('열람 기록 저장을 확인하지 못했습니다. 링크는 계속 열립니다. 목록 창을 다시 열어 확인하세요.',true);
    } finally {
        historyPending--;
        if (!historyPending) await syncHistory();
    }
}
function initHistory() {
    for (const id of ['megaHistoryStatus','telegramHistoryStatus']) document.getElementById(id).classList.add('hidden');
    if (!managedArchive) return Promise.resolve();
    const poll = () => { if (!document.hidden && modalReturnFocus) void syncHistory(); };
    window.addEventListener('focus', poll);
    document.addEventListener('visibilitychange', poll);
    setInterval(poll, 2000);
    const onOpen = e => {
        if (e.defaultPrevented || (e.type === 'auxclick' ? e.button !== 1 : e.button !== 0)) return;
        const a = e.target.closest('a[data-history-key]');
        if (a && a.getAttribute('href') !== '#') void recordHistory(a.dataset.historyKey, a.dataset.historyMeta ? JSON.parse(a.dataset.historyMeta) : undefined);
        // Never prevent default: Ctrl/click, new tabs, and tg:// continue as before.
    };
    document.addEventListener('click',onOpen,true);
    document.addEventListener('auxclick',onOpen,true);
    return syncHistory();
}

// 제목에 한글 음절 또는 자모가 있는지 한 번만 검사합니다.
const koreanTitlePattern = /[가-힣ᄀ-ᇿㄱ-ㆎꥠ-꥿ힰ-퟿]/;
const koreanTitleItems = new WeakSet();
const koreanTitleVoiceActors = new Set();
// Base64 텍스트를 바이트 배열로 복원하고 브라우저 내장 Gzip 해제 기능 사용.
async function loadArchiveData() {
    if (typeof DecompressionStream !== 'function') {
        throw new Error('이 브라우저는 Gzip 압축 해제를 지원하지 않습니다. 최신 Chrome, Edge, Firefox 등으로 열어 주세요.');
    }
    const node = document.getElementById('archive-data');
    const encoded = node.textContent;
    let bytes;
    if (typeof Uint8Array.fromBase64 === 'function') {
        bytes = Uint8Array.fromBase64(encoded);
    } else {
        const binary = atob(encoded);
        bytes = new Uint8Array(binary.length);
        for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    }
    const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'));
    const data = JSON.parse(await new Response(stream).text());
    if (!Array.isArray(data)) throw new Error('잘못된 데이터 형식입니다.');
    node.remove();
    return data;
}

document.addEventListener("DOMContentLoaded", async function() {
    await initTheme();
    const status = document.getElementById('loadStatus');
    document.addEventListener('keydown', event => {
        const modal = document.querySelector('[aria-modal="true"]:not(.hidden)');
        if (event.key === 'Escape') {
            if (modal) hideLinkModal(modal.id);
            else closeAllPopups();
        } else if (event.key === 'Tab' && modal) {
            const controls = modal.querySelectorAll('button:not([disabled]), a[href]');
            const first = controls[0], last = controls[controls.length - 1];
            if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
            else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
        }
    });
    const sheet = document.getElementById('optionsSheet');
    sheet.oncancel = event => { event.preventDefault(); finishSheet(false); };
    matchMedia('(max-width: 960px)').addEventListener('change', () => {
        if (sheet.open) finishSheet(false);
        closeAllPopups();
    });
    window.addEventListener('resize', closeAllPopups);
    window.addEventListener('scroll', closeAllPopups);
    document.querySelector('.table-shell').addEventListener('scroll', closeAllPopups);
    status.innerText = '압축된 데이터를 불러오는 중...';
    try {
        rawData = await loadArchiveData();
        rawData.forEach(item => {
            if (koreanTitlePattern.test(item.tt || '')) {
                koreanTitleItems.add(item);
                if (item.sw) koreanTitleVoiceActors.add(item.sw);
            }
        });
        await indexArchive();
        initFilterLists();
        await Promise.all([initFavorites(), initHistory()]);
        triggerSearch();
        const topButton = document.getElementById('backToTop');
        const updateTopButton = () => { topButton.hidden = window.scrollY < 400; };
        topButton.onclick = () => {
            window.scrollTo(0, 0);
            document.getElementById('themeToggle').focus({preventScroll:true});
        };
        updateTopButton();
        window.addEventListener('scroll', () => {
            updateTopButton();
            if (!modalReturnFocus && (window.innerHeight + window.scrollY) >= document.body.offsetHeight - 300) {
                renderNextBatch();
            }
        });
        document.getElementById('archive-main').removeAttribute('inert');
    } catch (error) {
        status.innerText = '데이터 로딩 실패: ' + error.message;
        status.setAttribute('role', 'alert');
        console.error(error);
    }
});

function initFilterLists() {
    let swSet = new Set(), dtSet = new Set(), scSet = new Set();
    rawData.forEach(item => {
        if(item.sw) swSet.add(item.sw);
        if(item.dt) dtSet.add(item.dt);
        if(item.sc) scSet.add(item.sc);
    });
    buildCheckboxList('seongwu', Array.from(swSet).sort());
    buildCheckboxList('date', Array.from(dtSet).sort((a,b) => compareDates(a,b,'desc')));
    buildCheckboxList('source', Array.from(scSet).sort());
}

function escapeHtml(value) {
    return String(value ?? '').replace(/[&<>"']/g, ch => ({
        '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
    })[ch]);
}

function buildCheckboxList(type, sortedList) {
    let container = document.getElementById('list-' + type);
    let html = `<label class="flex items-center gap-1 font-semibold pb-1 border-b">
        <input type="checkbox" id="all-${type}" checked onchange="toggleSelectAll('${type}', this.checked)"> (모두 선택)
    </label>`;
    sortedList.forEach(item => {
        html += `<label class="flex items-center gap-1 item-label">
            <input type="checkbox" class="chk-${type}" value="${escapeHtml(item)}" checked onchange="syncSelectAll('${type}')">
            <span>${escapeHtml(item)}</span>
        </label>`;
    });
    container.innerHTML = html;
}

function toggleSearchMode() {
    const btn = document.getElementById('searchModeBtn');
    const text = document.getElementById('modeText');

    if (searchMode === 'AND') {
        searchMode = 'OR';
        text.innerText = 'OR (하나라도)';
        btn.className = "px-2.5 py-1.5 rounded-lg text-xs font-bold flex items-center gap-1 border border-purple-500 bg-purple-50 text-purple-600";
    } else {
        searchMode = 'AND';
        text.innerText = 'AND (모두 포함)';
        btn.className = "px-2.5 py-1.5 rounded-lg text-xs font-bold flex items-center gap-1 border border-blue-500 bg-blue-50 text-blue-600";
    }

    if (document.getElementById('globalSearch').value.trim() !== '') {
        triggerSearch();
    }
}

// Same calendar-date rules as the Rust conversion, without UTC/time-zone shifts.
let dateStart = '', dateEnd = '';
function broadcastDateKey(text) {
    const m = /^(\d{4})-(\d{1,2})-(\d{1,2})(?=$|[ T])/.exec(text || '');
    if (!m) return '';
    const y = Number(m[1]), month = Number(m[2]), d = Number(m[3]);
    const days = [31, y % 4 === 0 && (y % 100 !== 0 || y % 400 === 0) ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if (!y || !d || d > (days[month - 1] || 0)) return '';
    return `${m[1]}-${String(month).padStart(2,'0')}-${String(d).padStart(2,'0')}`;
}
// Keep invalid dates last and preserve the original order within a broadcast day.
function compareDates(a, b, order) {
    const x = broadcastDateKey(a), y = broadcastDateKey(b);
    if (!x || !y) return Number(!x) - Number(!y);
    return (x < y ? -1 : x > y ? 1 : 0) * (order === 'asc' ? 1 : -1);
}
function localDateText(date) {
    return `${String(date.getFullYear()).padStart(4,'0')}-${String(date.getMonth()+1).padStart(2,'0')}-${String(date.getDate()).padStart(2,'0')}`;
}
function setRecentDates(days) {
    const end = new Date(), start = new Date(end);
    start.setDate(start.getDate() - (days - 1));
    document.getElementById('date-start').value = localDateText(start);
    document.getElementById('date-end').value = localDateText(end);
    if (!filterDraft) applyDateRange();
}
function dateRangeMessage(message, error = false) {
    const status = document.getElementById('date-range-status');
    status.textContent = message;
    status.classList.toggle('date-error', error);
}
function applyDateRange() {
    const start = document.getElementById('date-start'), end = document.getElementById('date-end');
    if (start.validity?.badInput || end.validity?.badInput || (start.value && !broadcastDateKey(start.value)) || (end.value && !broadcastDateKey(end.value))) {
        dateRangeMessage('올바른 날짜를 입력하세요.', true); return;
    }
    if (start.value && end.value && start.value > end.value) {
        dateRangeMessage('시작 날짜는 종료 날짜보다 늦을 수 없습니다.', true); return;
    }
    dateStart = start.value; dateEnd = end.value;
    dateRangeMessage(dateStart || dateEnd ? `적용: ${dateStart || '제한 없음'} ~ ${dateEnd || '제한 없음'}` : '');
    if (!filterDraft) applyPopup();
    return true;
}
function clearDateRange() {
    document.getElementById('date-start').value = '';
    document.getElementById('date-end').value = '';
    if (!filterDraft) applyDateRange();
}

let filterDraft = null;
let currentSort = '';

function openSheet(type) {
    closeAllPopups();
    const sheet = document.getElementById('optionsSheet');
    const filters = document.getElementById('sheetFilters');
    const sort = document.getElementById('sortChoice');
    const filtering = type === 'filter';
    document.getElementById('sheetTitle').textContent = filtering ? '상세 필터' : '정렬';
    filters.hidden = !filtering;
    document.getElementById('clearSheet').hidden = !filtering;
    sort.hidden = filtering;
    sort.value = currentSort || 'dt desc';
    if (filtering) {
        // Move the existing controls so checkbox lists and handlers have a single owner.
        const slots = [];
        for (const [id, label] of [['popup-seongwu','스트리머'], ['popup-date','방송 날짜'],
            ['popup-source','출처'], ['koreanTitleFilter','한글 제목'], ['popup-link','MEGA · Telegram']]) {
            const node = document.getElementById(id);
            const marker = document.createComment(id);
            node.before(marker);
            slots.push({node, marker});
            const heading = document.createElement('h4');
            heading.textContent = label;
            filters.append(heading, node);
        }
        const values = [...filters.querySelectorAll('input,select')].map(node =>
            ({node, value: node.value, checked: node.checked}));
        filterDraft = {slots, values, status: document.getElementById('date-range-status').textContent};
        document.getElementById('date-start').value = dateStart;
        document.getElementById('date-end').value = dateEnd;
    }
    sheet.showModal();
    sheet.scrollTop = 0;
}

function clearSheetFilters() {
    for (const {node} of filterDraft.values) {
        if (node.type === 'checkbox') node.checked = true;
        else node.value = node.tagName === 'SELECT' ? 'all' : '';
    }
    for (const type of ['seongwu','date','source']) filterCheckboxes(type);
    dateRangeMessage('');
}

function finishSheet(apply) {
    const sheet = document.getElementById('optionsSheet');
    if (!sheet.open) return;
    if (filterDraft) {
        if (apply && !applyDateRange()) {
            document.getElementById('date-range-status').scrollIntoView({block:'center'});
            return;
        }
        if (!apply) {
            for (const {node, value, checked} of filterDraft.values) {
                if (node.type === 'checkbox') node.checked = checked;
                else node.value = value;
            }
            dateRangeMessage(filterDraft.status);
            for (const type of ['seongwu','date','source']) filterCheckboxes(type);
        }
        for (const {node, marker} of filterDraft.slots) marker.replaceWith(node);
        document.getElementById('sheetFilters').replaceChildren();
        filterDraft = null;
        sheet.close();
        if (apply) triggerSearch();
    } else {
        sheet.close();
        if (apply) sortTable(...document.getElementById('sortChoice').value.split(' '));
    }
}

function triggerSearch() {
    if (filterDraft) return;
    if (popupDraft) closeAllPopups();
    let globalKw = document.getElementById('globalSearch').value.toLowerCase().trim();
    const koreanFilter = document.getElementById('koreanTitleFilter').value;
    let selectedSw = new Set(Array.from(document.querySelectorAll('.chk-seongwu:checked')).map(c => c.value));
    let selectedDt = new Set(Array.from(document.querySelectorAll('.chk-date:checked')).map(c => c.value));
    let selectedSc = new Set(Array.from(document.querySelectorAll('.chk-source:checked')).map(c => c.value));
    let allSwChecked = document.getElementById('all-seongwu')?.checked;
    let allDtChecked = document.getElementById('all-date')?.checked;
    let allScChecked = document.getElementById('all-source')?.checked;

    let hasLinkChecked = document.getElementById('chk-has-link')?.checked ?? true;
    let noLinkChecked = document.getElementById('chk-no-link')?.checked ?? true;

    const hasTelegram = document.getElementById('chk-has-telegram')?.checked ?? true;
    const noTelegram = document.getElementById('chk-no-telegram')?.checked ?? true;

    filteredData = rawData.filter(item => {
        if (favoriteMode === "*" && !favoriteNames.has(item.sw)) return false;
        if (favoriteMode.startsWith("actor:") && item.sw !== favoriteMode.slice(6)) return false;
        if (koreanFilter === 'include' && !koreanTitleItems.has(item)) return false;
        if (koreanFilter === 'exclude' && koreanTitleItems.has(item)) return false;
    if (koreanFilter === 'cv' && !koreanTitleVoiceActors.has(item.sw)) return false;
        let matchSw = allSwChecked || selectedSw.has(item.sw);
        let matchDt = allDtChecked || selectedDt.has(item.dt);
        if (dateStart || dateEnd) {
            const day = broadcastDateKey(item.dt);
            if (!day || (dateStart && day < dateStart) || (dateEnd && day > dateEnd)) return false;
        }
        let matchSc = allScChecked || selectedSc.has(item.sc);
        const matchLink = (item.lk.length ? hasLinkChecked : noLinkChecked)
            && (item.tg?.length ? hasTelegram : noTelegram);
        let matchKw = true;

        if (globalKw) {
            let fullText = (item.sw + " " + item.dt + " " + item.tt + " " + item.sc).toLowerCase();
            let keywords = globalKw.split(/\s+/).filter(k => k.length > 0);

            if (searchMode === 'AND') {
                matchKw = keywords.every(kw => fullText.includes(kw));
            } else {
                matchKw = keywords.some(kw => fullText.includes(kw));
            }
        }
        return matchSw && matchDt && matchSc && matchLink && matchKw;
    });

    const activeFilters = {
        'popup-seongwu': !allSwChecked,
        'popup-date': Boolean(!allDtChecked || dateStart || dateEnd),
        'popup-source': !allScChecked,
        'popup-link': !hasLinkChecked || !noLinkChecked || !hasTelegram || !noTelegram
    };
    const count = Object.values(activeFilters).filter(Boolean).length + Number(koreanFilter !== 'all');
    document.getElementById('filterButton').textContent = count ? `필터 (${count})` : '필터';
    for (const button of document.querySelectorAll('[aria-controls^="popup-"]')) {
        const active = activeFilters[button.getAttribute('aria-controls')];
        button.classList.toggle('filter-active', Boolean(active));
        button.title = active ? '필터 적용됨' : '정렬 및 필터';
    }
    document.getElementById('tableBody').innerHTML = "";
    renderedCount = 0;
    document.getElementById('totalCount').innerText = `${filteredData.length.toLocaleString()} / ${rawData.length.toLocaleString()}개`;
    if (currentSort) sortTable(...currentSort.split(' '));
    else renderNextBatch();
}

function safeMega(url) { return typeof url === "string" && /^https:\/\/mega(?:\.co)?\.nz\/[^\s]*$/.test(url) ? url : "#"; }

function renderNextBatch() {
    if (renderedCount >= filteredData.length) {
        document.getElementById('loadStatus').innerText = filteredData.length === 0 ? "검색 결과가 없습니다." : "모든 항목을 불러왔습니다.";
        return;
    }
    let nextBatch = filteredData.slice(renderedCount, renderedCount + PAGE_SIZE);
    let fragment = document.createDocumentFragment();

    nextBatch.forEach(item => {
        let tr = document.createElement('tr');
        tr.className = "hover:bg-gray-50 border-b text-sm align-middle";
        const idx = rowIndices.get(item);
        const previewCount = Array.isArray(item.tg) ? item.tg.length : 0;
        const previewHtml = previewCount ? `<button onclick="openTelegramModal(${idx})" class="archive-link-button">Telegram (${previewCount})</button>` : '<span class="text-gray-400 text-xs whitespace-nowrap">없음</span>';
        const linksHtml = item.lk.length ? `<button onclick="openDownloadModal(${idx})" class="archive-link-button">MEGA (${item.lk.length})</button>` : '<span class="text-gray-400 text-xs whitespace-nowrap">링크 없음</span>';

        tr.innerHTML = `
            ${favoriteVisible ? `<td class="favorite-cell">${item.sw ? `<button type="button" class="favorite-star ${favoriteNames.has(item.sw)?"selected":""} ${managedArchive?"":"readonly"}" data-actor="${escapeHtml(item.sw)}" aria-label="${escapeHtml(item.sw)} 즐겨찾기" aria-pressed="${favoriteNames.has(item.sw)}" title="${managedArchive?"즐겨찾기 등록/해제":"읽기 전용"}" ${!managedArchive||!favoriteReady||favoriteBusy?"disabled":""}>${favoriteNames.has(item.sw)?"★":"☆"}</button>` : ""}</td>` : ""}
            <td class="actor-cell px-4 py-3 font-semibold text-gray-900" title="${escapeHtml(item.sw)}">${escapeHtml(item.sw)}</td>
            <td class="px-4 py-3 text-gray-600 whitespace-nowrap">${escapeHtml(item.dt)}</td>
            <td class="title-cell px-4 py-3 text-gray-800">${escapeHtml(item.tt)}</td>
            <td class="source-cell px-4 py-3 text-gray-600"><span class="bg-gray-100 px-2 py-0.5 rounded border border-gray-300 text-xs inline-block">${escapeHtml(item.sc)}</span></td>
            <td class="px-4 py-3 text-gray-600 font-medium whitespace-nowrap">${previewHtml}</td>
            <td class="px-4 py-3 whitespace-nowrap">${linksHtml}</td>
        `;
        fragment.appendChild(tr);
    });

    document.getElementById('tableBody').appendChild(fragment);
    renderedCount += nextBatch.length;
    document.getElementById('loadStatus').innerText = renderedCount === filteredData.length
        ? '모든 항목을 불러왔습니다.' : `표시 중: ${renderedCount.toLocaleString()} / ${filteredData.length.toLocaleString()}개 (스크롤을 내리면 추가로 표시됩니다)`;
}

function modalBroadcast(id, item, count) {
    document.getElementById(id + 'Broadcast').textContent = `[${item.sw}] ${item.tt}`;
    document.getElementById(id + 'Details').textContent = [item.dt, `파일 ${count}개`].filter(Boolean).join(' · ');
}

function fileRow(name, detail, ext) {
    const row = document.createElement('div');
    row.className = 'link-modal-row';
    const info = document.createElement('div');
    info.className = 'link-file-info';
    const icon = document.createElement('span');
    icon.className = 'link-file-icon';
    icon.setAttribute('aria-hidden', 'true');
    // Only fixed SVG paths are interpolated; file data is assigned via textContent.
    const mark = /^(MP4|MKV|WEBM|AVI|MOV)$/i.test(ext) ? '<path d="m9 10 6 3-6 3z"/>' :
        /^(M4A|MP3|WAV|FLAC|AAC|OGG|OPUS)$/i.test(ext) ? '<path d="M11 15v-5l5-1v5"/><circle cx="9.5" cy="15.5" r="1.5"/><circle cx="14.5" cy="14.5" r="1.5"/>' :
        /^(RAR|ZIP|7Z|TAR|GZ)$/i.test(ext) ? '<path d="M11 9h2m-2 3h2m-2 3h2m-2 3h2"/>' :
        /^(PNG|JPG|JPEG|GIF|WEBP|BMP)$/i.test(ext) ? '<path d="m7 17 4-4 3 3 3-3"/><circle cx="9" cy="10" r="1"/>' : '';
    icon.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3h8l4 4v14H6zM14 3v5h4"/>${mark}</svg>`;
    const labels = document.createElement('div');
    labels.className = 'link-file-labels';
    const title = document.createElement('div');
    title.className = 'link-file-name'; title.textContent = name;
    labels.appendChild(title);
    if (detail) {
        const sub = document.createElement('div');
        sub.className = 'text-xs text-gray-500'; sub.textContent = detail;
        labels.appendChild(sub);
    }
    info.appendChild(icon); info.appendChild(labels); row.appendChild(info);
    const actions = document.createElement('div');
    actions.className = 'link-modal-actions';
    const buttons = document.createElement('div');
    buttons.className = 'link-modal-buttons';
    actions.appendChild(buttons); row.appendChild(actions);
    return {row, actions, buttons};
}

function openDownloadModal(dataIndex) {
    const item = rawData[dataIndex];
    if (!item || !item.lk?.length) return;
    modalBroadcast('modalTitle', item, item.lk.length);
    const container = document.getElementById('modalLinkContainer');
    container.replaceChildren();
    item.lk.forEach(l => {
        const {row, actions, buttons} = fileRow(l.ext || '?', l.size || '', l.ext || '');
        const a = document.createElement('a');
        a.href = safeMega(l.url); a.target = '_blank'; a.rel = 'noopener noreferrer';
        a.className = 'neutral-button';
        a.textContent = '다운로드';
        bindHistory(a,item,l,'download'); buttons.appendChild(a);
        if (managedArchive) actions.appendChild(historyCaption(l));
        container.appendChild(row);
    });
    showLinkModal('downloadModal');
    void syncHistory();
}

// For plain message URLs, construct official Telegram app deep links.
// Other valid URLs (e.g. with topic/query parameters) use the original HTTPS link.
function telegramAppUrl(url) {
    let m = /^https:\/\/t\.me\/c\/(\d+)\/(\d+)$/.exec(url);
    if (m) return `tg://privatepost?channel=${m[1]}&post=${m[2]}`;
    m = /^https:\/\/t\.me\/([A-Za-z0-9_]+)\/(\d+)$/.exec(url);
    if (m && m[1] !== 'c') return `tg://resolve?domain=${m[1]}&post=${m[2]}`;
    return null;
}

// 웹 연결은 Telegram Web K로 고정합니다. 일반 게시물 링크만 변환합니다.
function telegramWebKUrl(url) {
    const app = telegramAppUrl(url);
    if (!app) return null;
    return 'https://web.telegram.org/k/#?tgaddr=' + encodeURIComponent(app);
}

// A user gesture requests a separate window. Keep normal anchor fallback on block.
function openTelegramPopup(event, url) {
    if (event.defaultPrevented || event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    let popup;
    try {
        popup = window.open('about:blank', '_blank', 'popup=yes,width=900,height=700,resizable=yes,scrollbars=yes');
        if (!popup) return; // Browser blocked the popup: keep the normal safe link.
        popup.opener = null; // Detach before navigating to the external service.
        popup.location.replace(url);
        event.preventDefault();
    } catch (_) {
        try { if (popup) popup.close(); } catch (_) {}
    }
}
function openTelegramModal(dataIndex) {
    const item = rawData[dataIndex];
    if (!item || !Array.isArray(item.tg) || !item.tg.length) return;
    modalBroadcast('telegramTitle', item, item.tg.length);
    const container = document.getElementById('telegramLinkContainer');
    container.replaceChildren();
    item.tg.forEach((link, i) => {
        if (typeof link.url !== 'string' || !link.url.startsWith('https://t.me/')) return;
        const ext = typeof link.name === 'string' ? (link.name.match(/\.([a-z0-9]{1,8})$/i)?.[1] || '').toUpperCase() : '';
        const {row, actions, buttons} = fileRow(link.name || `미리보기 ${i+1}`, ext, ext);
        const app = telegramAppUrl(link.url);
        const a = document.createElement('a');
        a.href = app || link.url;
        if (!app) {
            a.target = '_blank';
            a.rel = 'noopener noreferrer';
            a.title = '특수 게시물 링크는 원본 주소를 통해 앱에서 엽니다.';
        }
        a.className = 'neutral-button';
        a.textContent = '앱에서 열기';
        buttons.appendChild(a);
        const k = telegramWebKUrl(link.url);
        const web = document.createElement(k ? 'a' : 'span');
        web.textContent = '웹에서 열기';
        if (k) {
            web.href = k;
            web.target = '_blank';
            web.rel = 'noopener noreferrer';
            web.addEventListener('click', event => openTelegramPopup(event, k));
            web.className = 'neutral-button';
        } else {
            web.className = 'border bg-gray-100 text-gray-400 text-xs px-2.5 py-1.5 rounded whitespace-nowrap cursor-not-allowed';
            web.title = '이 링크 형식은 Web K 직접 연결을 지원하지 않습니다. 앱에서 열기를 이용하세요.';
            web.setAttribute('aria-disabled', 'true');
        }
        bindHistory(a,item,link,'app');
        if (k) bindHistory(web,item,link,'web');
        buttons.appendChild(web);
        if (managedArchive) actions.appendChild(historyCaption(link));
        container.appendChild(row);
    });
    showLinkModal('telegramModal');
    void syncHistory();
}

let modalReturnFocus = null;
function showLinkModal(id) {
    closeAllPopups();
    modalReturnFocus = document.activeElement;
    const modal = document.getElementById(id);
    modal.classList.remove('hidden');
    document.getElementById('archive-main').setAttribute('inert', '');
    modal.querySelector('button').focus();
}
function hideLinkModal(id, event) {
    if (event && event.target.id !== id) return;
    document.getElementById(id).classList.add('hidden');
    document.getElementById('archive-main').removeAttribute('inert');
    if (modalReturnFocus?.isConnected) modalReturnFocus.focus();
    else document.getElementById('themeToggle').focus();
    modalReturnFocus = null;
}
function closeTelegramModal(e) { hideLinkModal('telegramModal', e); }
function closeModal(e) { hideLinkModal('downloadModal', e); }

function sortTable(key, order) {
    currentSort = key + ' ' + order;
    filteredData.sort((a, b) => {
        if (key === 'dt') return compareDates(a.dt, b.dt, order) || rowIndices.get(a) - rowIndices.get(b);
        let valA = a[key] || '';
        let valB = b[key] || '';
        if (order === 'asc') return valA.localeCompare(valB, 'ko', {numeric: true});
        else return valB.localeCompare(valA, 'ko', {numeric: true});
    });
    document.getElementById('tableBody').innerHTML = "";
    renderedCount = 0;
    renderNextBatch();
    closeAllPopups();
}

async function toggleTheme() {
    const button = document.getElementById('themeToggle');
    if (button.disabled) return;
    const next = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
    applyTheme(next);
    try { localStorage.setItem(THEME_KEY, next); } catch (_) {}
    if (!managedArchive) return;
    button.disabled = true;
    try {
        await themeRequest({dark_mode: next === 'dark'});
        button.title = '';
    } catch (_) {
        button.title = '테마 저장 실패: GUI 연결을 확인하세요.';
        button.textContent += ' (저장 실패)';
    } finally { button.disabled = false; }
}

let popupDraft = null;
function applyPopup() {
    popupDraft = null;
    closeAllPopups();
    triggerSearch();
}

function togglePopup(e, type) {
    e.stopPropagation();
    let pop = document.getElementById('popup-' + type);
    let isVisible = pop.style.display === 'block';
    closeAllPopups();
    if (!isVisible) {
        const status = document.getElementById('date-range-status');
        popupDraft = {type, status:status.textContent, error:status.classList.contains('date-error'),
            inputs:[...pop.querySelectorAll('input')].map(node => ({node, value:node.value, checked:node.checked}))};
        const button = e.currentTarget;
        const rect = button.getBoundingClientRect();
        pop.style.display = 'block';
        pop.style.left = `${Math.max(8, Math.min(rect.left, window.innerWidth - pop.offsetWidth - 8))}px`;
        pop.style.top = `${Math.max(8, Math.min(rect.bottom + 4, window.innerHeight - pop.offsetHeight - 8))}px`;
        button.setAttribute('aria-expanded', 'true');
    }
}

function closeAllPopups() {
    if (popupDraft) {
        const {type, inputs, status, error} = popupDraft;
        popupDraft = null;
        for (const {node, value, checked} of inputs) {
            if (node.type === 'checkbox') node.checked = checked;
            else node.value = value;
        }
        if (type !== 'link') filterCheckboxes(type);
        if (type === 'date') dateRangeMessage(status, error);
    }
    document.querySelectorAll('.excel-popup').forEach(p => p.style.display = 'none');
    document.querySelectorAll('[aria-controls^="popup-"]').forEach(b => b.setAttribute('aria-expanded', 'false'));
}

function filterCheckboxes(type) {
    let kw = document.getElementById('search-' + type).value.toLowerCase();
    document.querySelectorAll('#list-' + type + ' .item-label').forEach(lbl => {
        lbl.style.display = lbl.textContent.toLowerCase().includes(kw) ? 'flex' : 'none';
    });
}

function syncSelectAll(type) {
    const boxes = Array.from(document.querySelectorAll('.chk-' + type));
    const master = document.getElementById('all-' + type);
    if (master) master.checked = boxes.every(box => box.checked);
}

function toggleSelectAll(type, checked) {
    document.querySelectorAll('.chk-' + type).forEach(chk => chk.checked = checked);
}

function resetAllFilters() {
    closeAllPopups();
    currentSort = '';
    dateStart = dateEnd = '';
    document.getElementById('date-start').value = '';
    document.getElementById('date-end').value = '';
    dateRangeMessage('');
    favoriteMode = "";
    document.getElementById("favoriteFilter").value = "";
    document.getElementById('globalSearch').value = "";
    if (searchMode !== 'AND') toggleSearchMode();
    document.getElementById('koreanTitleFilter').value = 'all';
    ['seongwu', 'date', 'source'].forEach(type => {
        document.getElementById('search-' + type).value = '';
        filterCheckboxes(type);
        document.querySelectorAll('.chk-' + type).forEach(c => c.checked = true);
        let allBox = document.getElementById('all-' + type);
        if(allBox) allBox.checked = true;
    });
    for (const id of ['chk-has-telegram','chk-no-telegram']) {
        const box = document.getElementById(id);
        if (box) box.checked = true;
    }
    let hasLinkBox = document.getElementById('chk-has-link');
    let noLinkBox = document.getElementById('chk-no-link');
    if(hasLinkBox) hasLinkBox.checked = true;
    if(noLinkBox) noLinkBox.checked = true;
    triggerSearch();
}
