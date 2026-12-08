// Node mock: the applied date range combines with existing filters, without network requests.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const nodes = new Map();
function node() { return {value:'',checked:true,innerHTML:'',innerText:'',textContent:'',children:[],style:{},classList:{toggle(){}},setAttribute(){},appendChild(n){this.children.push(n)}}; }
const get = id => { if (!nodes.has(id)) nodes.set(id,node()); return nodes.get(id); };
let selectedDates = [];
const context = vm.createContext({console, location:{protocol:'file:'}, document:{getElementById:get,addEventListener(){},querySelectorAll(s){return s==='.chk-date:checked'?selectedDates:[]},createElement:node,createDocumentFragment:node},window:{addEventListener(){}}});
vm.runInContext(fs.readFileSync(path.join(__dirname,'../assets/script.js'),'utf8'), context);
const run = s => vm.runInContext(s,context);
get('koreanTitleFilter').value='all';
run(`rawData=['2024-02-29','2024-3-1 23:59:59','2024-03-02T00:00:00','2024-02-30','','invalid','2024-03-03'].map((dt,i)=>({sw:i%2?'B':'A',dt,tt:'title '+i+(i===2?' unique':''),sc:'source',hl:false,lk:[]}));`);
const titles=()=>JSON.parse(run('JSON.stringify(filteredData.map(r=>r.tt))'));
function apply(start,end){get('date-start').value=start;get('date-end').value=end;run('applyDateRange()');}
apply('2024-02-29','2024-03-02');assert.deepEqual(titles(),['title 0','title 1','title 2 unique']);
apply('2024-03-02','2024-03-02');assert.deepEqual(titles(),['title 2 unique']);
apply('2024-03-03','2024-03-01');assert.match(get('date-range-status').textContent,/늦을 수 없습니다/);assert.deepEqual(titles(),['title 2 unique']);
apply('','2024-03-01');assert.deepEqual(titles(),['title 0','title 1']);
apply('2024-03-01','');assert.deepEqual(titles(),['title 1','title 2 unique','title 6']);
run('favoriteMode="actor:A";triggerSearch()');assert.deepEqual(titles(),['title 2 unique','title 6']);
get('globalSearch').value='unique';run('triggerSearch()');assert.deepEqual(titles(),['title 2 unique']);
run('resetAllFilters()');assert.equal(titles().length,7);assert.equal(get('date-start').value,'');
get('all-date').checked=false;selectedDates=[{value:'2024-03-02T00:00:00'}];apply('2024-03-01','2024-03-03');assert.deepEqual(titles(),['title 2 unique']);
run('clearDateRange()');assert.deepEqual(titles(),['title 2 unique']);
selectedDates=[];run('resetAllFilters()');
for(const days of [7,30,90]){run(`setRecentDates(${days})`);const end=new Date();const start=new Date(end);start.setDate(start.getDate()-days+1);assert.equal(get('date-end').value,run('localDateText(new Date())'));assert.equal(get('date-start').value,`${start.getFullYear()}-${String(start.getMonth()+1).padStart(2,'0')}-${String(start.getDate()).padStart(2,'0')}`);}
assert.equal(run('broadcastDateKey("1900-02-29")'),'');assert.equal(run('broadcastDateKey("2000-02-29")'),'2000-02-29');assert.equal(run('broadcastDateKey("2024-13-1")'),'');assert.equal(run('broadcastDateKey("2024-02-291")'),'');
console.log('PASS: inclusive date ranges, single/open bounds, leap days, invalid dates, combined filters, reset and recent days');
