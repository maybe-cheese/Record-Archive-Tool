// Node 18+: browser/API mock; all links below are synthetic.
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const path = require('node:path');
const {webcrypto} = require('node:crypto');
const code = fs.readFileSync(path.join(__dirname,'../assets/script.js'),'utf8');
function make(standalone=false) {
    const nodes=new Map(), events=new Map(), db=new Map(), calls=[], timers=[];
    let holdGet=null, holdPost=null;
    let fail=false;
    function node(tag='') { return {tag,value:'',checked:true,disabled:false,textContent:'',innerText:'',innerHTML:'',children:[],dataset:{},title:'',style:{},classList:{values:new Set(),toggle(k,v){v?this.values.add(k):this.values.delete(k)},remove(k){this.values.delete(k)},add(k){this.values.add(k)}},setAttribute(){},removeAttribute(){},querySelector(){return {focus(){}}},replaceChildren(...args){this.children=args},add(x){this.children.push(x)},appendChild(x){this.children.push(x)},addEventListener(){}}; }
    const get=id=>{if(!nodes.has(id))nodes.set(id,node());return nodes.get(id)};
    get('historyFilter').value='all';get('historyService').value='all';get('koreanTitleFilter').value='all';
    const loc=standalone?{protocol:'file:',hostname:'',pathname:'/archive.html',href:'file:///archive.html'}:{protocol:'http:',hostname:'127.0.0.1',pathname:'/s/'+'a'.repeat(32)+'/',href:'http://127.0.0.1:12345/s/'+'a'.repeat(32)+'/'};
    const ctx=vm.createContext({console,setInterval:fn=>timers.push(fn),URL,AbortSignal,TextEncoder,crypto:webcrypto,Option:function(t,v){this.text=t;this.value=v},location:loc,document:{hidden:false,activeElement:{},addEventListener(k,fn,capture){events.set(k,fn); if(k==="click"||k==="auxclick") assert.equal(capture,true)},getElementById:get,querySelectorAll(selector){const found=[];const visit=n=>{if(!n.dataset)return;if(selector==='[data-history-caption]' && n.dataset.historyCaption!==undefined)found.push(n);n.children?.forEach(visit)};nodes.forEach(visit);return found},createDocumentFragment:()=>node(),createElement:node},window:{addEventListener(){}},fetch:async(url,o)=>{
        calls.push([String(url),o]);if(fail)throw Error('offline');
        if(String(url).endsWith('/favorites'))return {ok:true,json:async()=>({names:[]})};
        if(o.method==='POST'){const {key}=JSON.parse(o.body);let old=db.get(key);const entry={key,first_open:old?.first_open||100,last_open:200,count:(old?.count||0)+1};db.set(key,entry);const hold=holdPost;holdPost=null;return{ok:true,json:async()=>{if(hold)await hold;return {entry}}};}
        const entries=[...db.values()];const hold=holdGet;holdGet=null;return{ok:true,json:async()=>{if(hold)await hold;return {entries}}};
    }});
    vm.runInContext(code,ctx);
    return {run:s=>vm.runInContext(s,ctx),get,events,db,calls,timers,fail:v=>fail=v,holdGet:p=>holdGet=p,holdPost:p=>holdPost=p};
}
(async()=>{
    const t=make(), {run,get,db,calls}=t;
    assert.equal(run(`megaKey('https://mega.nz/file/Ab_1-#secret')`),'mega:file:Ab_1-');
    assert.equal(run(`megaKey('https://mega.co.nz/#!Ab_1-!other')`),'mega:file:Ab_1-');
    assert.equal(run(`megaKey('https://mega.nz/folder/ABC#key/file/DEF')`),'mega:folder:ABC:file:DEF');
    assert.equal(run(`megaKey('https://example.com/file/x')`),null);
    assert.equal(run(`telegramKey('https://t.me/c/00123/5/00456?single')`),'telegram:private:123:456');
    assert.equal(run(`telegramKey('https://t.me/Some_User/456')`),'telegram:public:some_user:456');
    assert.equal(run(`telegramKey('https://t.me/joinchat/456')`),null);
    const hashed=await run(`fallbackMegaKey('https://mega.nz/unknown#private-key')`);assert.match(hashed,/^mega:sha256:[a-f0-9]{64}$/);
    run(`rawData=[{sw:'성우 A',dt:'x',tt:'one',sc:'A',lk:[{url:'https://mega.nz/file/x#key',ext:'MP4',size:'1 MB'}],tg:[{url:'https://t.me/c/123/456',name:'one'}],hl:true},{sw:'성우 B',dt:'y',tt:'two',sc:'B',lk:[{url:'https://mega.co.nz/#!x!key',ext:'MP4',size:'1 MB'}],hl:true},{sw:'C',dt:'z',tt:'three',sc:'A',lk:[],hl:false}];`);
    await run('indexArchive()');await run('initFavorites()');await run('initHistory()');
    run('triggerSearch()');const first=get('tableBody').children.at(-1).children[0].innerHTML;
    assert.match(first,/<td class="favorite-cell">/);assert.match(first,/<td class="actor-cell px-4 py-3 font-semibold text-gray-900" title="성우 A">성우 A<\/td>/);
    assert.match(first,/MEGA \(1\)/);assert.match(first,/Telegram \(1\)/);assert.doesNotMatch(first,/data-history|열람|미열람/);
    run('openDownloadModal(0)');const mega=get('modalLinkContainer').children[0];
    const megaAction=mega.children[1];const download=megaAction.children[0].children[0];
    assert.equal(download.dataset.historyKey,'mega:file:x');assert.equal(megaAction.children[1].textContent,'미열람');
    assert.equal(download.textContent,'다운로드');assert.equal(download.className,'neutral-button');
    assert.equal(mega.children[0].children[1].children[0].textContent,'MP4');
    assert.equal(mega.children[0].children[1].children[1].textContent,'1 MB');
    assert(get('megaHistoryStatus').classList.values.has('hidden'));
    assert.equal(JSON.parse(download.dataset.historyMeta).actor,'성우 A');assert.equal(JSON.parse(download.dataset.historyMeta).method,'download');
    assert.doesNotMatch(download.dataset.historyMeta,/https:\/\/|#key/);
    const event=(key,type='click',button=0,meta)=>({type,button,defaultPrevented:false,target:{closest:()=>({dataset:{historyKey:key,historyMeta:meta},getAttribute:()=> 'https://example.invalid'})}});
    t.events.get('click')(event('mega:file:x','click',0,download.dataset.historyMeta));await new Promise(resolve=>setImmediate(resolve));
    assert.equal(db.get('mega:file:x').count,1);const post=calls.filter(c=>c[1].method==='POST').at(-1)[1];assert.equal(post.keepalive,true);assert.equal(JSON.parse(post.body).meta.method,'download');
    run('openTelegramModal(0)');const row=get('telegramLinkContainer').children[0];const actions=row.children[1];const buttons=actions.children[0].children;
    assert.equal(buttons[0].dataset.historyKey,buttons[1].dataset.historyKey);assert.equal(actions.children[1].textContent,'미열람');
    assert.equal(JSON.parse(buttons[0].dataset.historyMeta).method,'app');assert.equal(JSON.parse(buttons[1].dataset.historyMeta).method,'web');
    await run('recordHistory("telegram:private:123:456")');
    run('openTelegramModal(0)');assert.equal(get('telegramLinkContainer').children[0].children[1].children[1].textContent,'열람 1회');
    t.events.get('auxclick')(event('mega:file:x','auxclick',1));await new Promise(resolve=>setImmediate(resolve));assert.equal(db.get('mega:file:x').count,2);
    t.events.get('auxclick')(event('mega:file:x','auxclick',2));assert.equal(db.get('mega:file:x').count,2);
    run('historyEntries.clear()');await run('syncHistory()');assert.equal(run('historyEntries.get("mega:file:x").count'),2);
    t.fail(true);await run('recordHistory("mega:file:x")');assert.match(get('megaHistoryStatus').textContent,/조회 실패|확인하지 못했습니다/);assert(!get('megaHistoryStatus').classList.values.has('hidden'));assert.equal(db.get('mega:file:x').count,2);
    t.fail(false);run('resetAllFilters()');assert.equal(run('filteredData.length'),3);assert.equal(run('historyEntries.size'),2);
    // External GUI deletion: lower count, zero/missing key, complete reset and visible modal polling.
    db.set('mega:file:x',{key:'mega:file:x',count:1,first_open:200,last_open:200});
    run('openDownloadModal(0)');await new Promise(resolve=>setImmediate(resolve));
    assert.equal(run('historyEntries.get("mega:file:x").count'),1);
    assert.equal(get('modalLinkContainer').children[0].children[1].children[1].textContent,'열람 1회');
    db.delete('mega:file:x');t.timers.at(-1)();await new Promise(resolve=>setImmediate(resolve));
    assert.equal(get('modalLinkContainer').children[0].children[1].children[1].textContent,'미열람');
    // A delayed GET started before a click must not overwrite a newer DB state.
    let release; t.holdGet(new Promise(r=>release=r));const stale=run('syncHistory()');
    await run('recordHistory("mega:file:x")');release();await stale;await new Promise(r=>setImmediate(r));
    assert.equal(run('historyEntries.get("mega:file:x").count'),1);
    // A delayed successful POST response must not resurrect a GUI-deleted entry.
    t.holdPost(new Promise(r=>release=r));const writing=run('recordHistory("mega:file:x")');
    await new Promise(r=>setImmediate(r));db.clear();release();await writing;
    assert.equal(run('historyEntries.size'),0);assert.equal(get('modalLinkContainer').children[0].children[1].children[1].textContent,'미열람');
    const before=calls.length;run('document.hidden=true');t.timers.at(-1)();assert.equal(calls.length,before);
    const single=make(true);single.run(`rawData=[{sw:'A',dt:'x',tt:'one',sc:'A',lk:[{url:'https://mega.nz/file/x#key',ext:'MP4',size:'1 MB'}],hl:true}];`);await single.run('indexArchive()');await single.run('initFavorites()');await single.run('initHistory()');single.run('triggerSearch()');
    const html=single.get('tableBody').children.at(-1).children[0].innerHTML;assert.doesNotMatch(html,/favorite-cell|data-history-key/);assert.equal(single.calls.length,0);assert(single.get('favoriteColumn').classList.values.has('hidden'));assert(single.get('megaHistoryStatus').classList.values.has('hidden'));single.run('openDownloadModal(0)');assert.equal(single.get('modalLinkContainer').children[0].children[1].children.length,1);
    console.log('PASS: history identifiers, click/auxclick, shared Telegram IDs, modal-only labels, metadata, persistence reload, failure, standalone, dedicated favorite column');
})().catch(e=>{console.error(e);process.exitCode=1});
