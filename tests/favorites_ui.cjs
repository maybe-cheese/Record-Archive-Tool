// Run with Node 18+; a small DOM and HTTP API mock, not a real browser or Rust test.
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const path = require('node:path');
const code = fs.readFileSync(path.join(__dirname,'../assets/script.js'),'utf8');
function node(value='') {return {value,checked:true,disabled:false,textContent:'',innerHTML:'',innerText:'',children:[],dataset:{},classList:{toggle(){}},setAttribute(){},replaceChildren(...args){this.children=args},add(x){this.children.push(x)},appendChild(x){this.children.push(x)},addEventListener(){}}}
const nodes = new Map();const get=id=>{if(!nodes.has(id))nodes.set(id,node());return nodes.get(id)};
get('koreanTitleFilter').value='all';get('globalSearch').value='';
let calls=[], stored=new Set(), snapshot=[], fail=false, delayed=null, intervals=[];
const c=vm.createContext({console,setInterval:fn=>intervals.push(fn),setTimeout:()=>0,URL,AbortSignal,Option:function(t,v){this.text=t;this.value=v},location:{protocol:'http:',hostname:'127.0.0.1',pathname:'/s/'+'a'.repeat(32)+'/',href:'http://127.0.0.1:12345/s/'+'a'.repeat(32)+'/'},document:{addEventListener(){},getElementById:get,querySelectorAll(){return []},createDocumentFragment:()=>node(),createElement:()=>node()},window:{addEventListener(){}},fetch:async(url,options)=>{calls.push([String(url),options]);if(fail)throw Error('offline');if(String(url).endsWith('/export')){assert.equal(options.body,'{}');snapshot=[...stored];return{ok:true,json:async()=>({names:snapshot})}}if(delayed && !options.body){const names=[...stored];await delayed;return {ok:true,json:async()=>({names})}}if(options.body){const {name,selected}=JSON.parse(options.body);if(selected)stored.add(name);else stored.delete(name)}return{ok:true,json:async()=>({names:[...stored]})}}});
vm.runInContext(code,c);
const run=s=>vm.runInContext(s,c);
(async()=>{
  assert.equal(run('managedArchive'),true);
  run(`rawData=[{sw:'성우 A',dt:'x',tt:'one',sc:'RPLAY',lk:[],hl:false},{sw:'성우 A',dt:'y',tt:'two',sc:'Twitch',lk:[],hl:false},{sw:'A & "B"',dt:'x',tt:'three',sc:'RPLAY',lk:[],hl:false}];`);
  await run('initFavorites()');assert.equal(run('favoriteReady'),true);assert.equal(intervals.length,0);
  await run('syncFavorites({name:"성우 A",selected:true})');assert.equal(stored.size,1);assert.equal(get('favoriteStatus').textContent,'');assert.deepEqual(snapshot,[]);
  assert.equal(calls[1][0],'http://127.0.0.1:12345/s/'+'a'.repeat(32)+'/api/favorites');assert.equal(calls[1][1].headers['Content-Type'],'application/json');
  run('favoriteMode="*";triggerSearch()');assert.equal(run('filteredData.length'),2);
  run('favoriteMode="actor:성우 A";triggerSearch()');assert.equal(run('filteredData.length'),2);
  get('globalSearch').value='two';run('triggerSearch()');assert.equal(run('filteredData.length'),1);
  run('resetAllFilters()');assert.equal(run('filteredData.length'),3);assert.equal(run('favoriteNames.size'),1);
  await run(`syncFavorites({name:'A & "B"',selected:true})`);assert.equal(stored.size,2);
  run('favoriteNames.clear()');await run('syncFavorites(undefined,true)');assert.equal(run('favoriteNames.size'),2);
  run(`favoriteMode='actor:A & "B"';triggerSearch()`);assert.equal(run('filteredData.length'),1);
  await run(`syncFavorites({name:'A & "B"',selected:false})`);assert.equal(run('favoriteMode'),'*');assert.equal(run('filteredData.length'),2);
  fail=true;await run('syncFavorites({name:"성우 A",selected:false})');assert.equal(run('favoriteReady'),false);assert.equal(stored.size,1);assert.match(get('favoriteStatus').textContent,/실패/);
  fail=false;await run('syncFavorites()');assert.equal(run('favoriteReady'),true);
  // GUI edits the same DB while the browser is open.
  stored.add('A & "B"');await run('refreshFavorites()');assert.equal(run('favoriteNames.size'),2);
  stored.delete('성우 A');await run('refreshFavorites()');assert.equal(run('filteredData.length'),1);
  let release;delayed=new Promise(resolve=>{release=resolve});
  const pending=run('refreshFavorites()');
  await run('syncFavorites({name:"성우 A",selected:true})');
  release();await pending;delayed=null;
  assert.equal(run('favoriteNames.has("성우 A")'),true);
  await run('syncFavorites(undefined,false,true)');assert.deepEqual(snapshot,[...stored]);assert.equal(get('favoriteStatus').textContent,'HTML 저장 완료');
  await run('syncFavorites({name:"third",selected:true})');assert.equal(stored.size,3);assert.equal(snapshot.length,2);
  fail=true;await run('syncFavorites(undefined,false,true)');assert.equal(run('favoriteReady'),true);assert.match(get('favoriteStatus').textContent,/HTML 저장 실패/);fail=false;
  await run('syncFavorites(undefined,false,true)');assert.equal(snapshot.length,3);
  fail=true;await run('refreshFavorites()');assert.equal(run('favoriteReady'),false);
  fail=false;await run('refreshFavorites()');assert.equal(run('favoriteReady'),true);
  assert.equal(run(`telegramWebKUrl('https://t.me/c/123/456')`),'https://web.telegram.org/k/#?tgaddr=tg%3A%2F%2Fprivatepost%3Fchannel%3D123%26post%3D456');
  assert.equal(run(`safeMega('javascript:alert(1)')`),'#');
  assert.equal(run(`safeMega('https://mega.nz/file/x#key')`),'https://mega.nz/file/x#key');
  console.log('PASS: mock DOM/API favorites, filtering, reset, persistence reload, failure/reconnect, link generation');
})().catch(e=>{console.error(e);process.exitCode=1});
