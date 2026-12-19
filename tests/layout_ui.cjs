// Optional offline Chromium DOM regression test; npm install --no-save playwright.
// No external MEGA/Telegram/network access. Synthetic archive and mocked popup/API.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { gzipSync } = require('node:zlib');
const { chromium } = require('playwright');
const assets = path.join(__dirname, '../assets');
const read = name => fs.readFileSync(path.join(assets, name), 'utf8');
const source = read('script.js'), css = read('style.css'), template = read('template.html');
const longName = '長い名前の声優 테스트 Voice actor with a long name '.repeat(2);
const records = Array.from({length:100}, (_, i) => ({sw:i<70?'짧은 이름':longName,dt:'2026-12-01',tt:`title ${i}`,sc:'Twitch',lk:[{url:'https://mega.nz/file/x#key',ext:'MP4',size:'1 MB'}],tg:[{url:'https://t.me/c/123/456',name:'長いファイル名_'+'very_long_file_name_'.repeat(12)+'.m4a'}],hl:false}));
const encoded = gzipSync(JSON.stringify(records)).toString('base64');

async function check(browser, managed) {
    const page = await browser.newPage({viewport:{width:1280,height:800}});
    try {
        await page.route('**/*', route => route.abort());
        let js = source;
        if (managed) {
            js = js.replace(/^const managedArchive = .*;$/m, 'const managedArchive = true;');
            assert(js.includes('const managedArchive = true;'));
            for (const [api, mock] of [['favorites/export','mock-export'],['favorites','mock-favorites'],['history','mock-history'],['theme','mock-theme']]) {
                js = js.replace(new RegExp(`new URL\\('api/${api}',\\s*location.href\\)`, 'g'), `'${mock}'`);
                assert(js.includes(`'${mock}'`));
            }
            js = `window.mockDark=false; window.mockHistory=[]; window.mockFavorites=[]; window.mockSnapshot=[]; window.fetch=async (url,o)=>{if(url==='mock-theme'){if(o.method==='POST')window.mockDark=JSON.parse(o.body).dark_mode;return {ok:true,json:async()=>({dark_mode:window.mockDark})}};if(url==='mock-export'){window.mockSnapshot=[...window.mockFavorites];return {ok:true,json:async()=>({names:window.mockSnapshot})}};return {ok:true,json:async()=>url==='mock-favorites'?{names:window.mockFavorites}:{entries:window.mockHistory}}};\n` + js;
        }
        const html = template.replace('__CSS_PLACEHOLDER__',()=>css).replace('__DATA_GZIP_BASE64_PLACEHOLDER__',()=>encoded).replace('__JS_PLACEHOLDER__',()=>js).replace('__FAVORITE_SNAPSHOT__',()=>JSON.stringify(['짧은 이름']));
        await page.setContent(html);
        const loc = selector => page.locator(selector);
        assert.equal(await loc('link[rel="icon"]').count(),1);
        assert(await page.evaluate(async () => {const img=new Image();img.src=document.querySelector('link[rel=icon]').href;await img.decode();return img.naturalWidth>0&&img.naturalHeight>0;}));
        await page.waitForFunction("document.querySelectorAll('.actor-cell').length===50");
        if (managed) {
            await page.evaluate('window.mockFavorites=["짧은 이름"]');
            await page.waitForTimeout(2200);
            assert.equal(await loc('.favorite-star.selected').count(),0);
            await page.evaluate('window.dispatchEvent(new Event("focus"))');
            await page.waitForFunction('document.querySelectorAll(".favorite-star.selected").length===50');
            await loc('#favoriteSave').click();
            await page.waitForFunction('window.mockSnapshot.length===1');
            assert.equal(await loc('#favoriteStatus').textContent(),'HTML 저장 완료');
        } else {
            assert.equal(await loc('.favorite-star.selected:disabled').count(),50);
            assert.equal(await loc('#favoriteHint').textContent(),'읽기 전용');
        }
        for (const order of ['asc','desc']) {
            assert(await page.evaluate(order => {
                sortTable('sw', 'asc');
                if (filteredData[0] === rawData[0]) sortTable('sw', 'desc');
                if (filteredData[0] === rawData[0]) return false;
                sortTable('dt', order);
                return filteredData.every((item, i) => item === rawData[i]);
            }, order));
        }
        await loc('[onclick="resetAllFilters()"]').click();
        await loc('[aria-controls="popup-source"]').click();
        await loc('#all-source').uncheck();
        await page.keyboard.press('Escape');
        await loc('[onclick="triggerSearch()"]').click();
        assert.equal(await page.evaluate('filteredData.length'),100);
        await loc('[aria-controls="popup-seongwu"]').click();
        await loc('#search-seongwu').fill('짧은');
        assert.equal(await loc('#list-seongwu .item-label:visible').count(),1);
        await loc('#popup-seongwu [onclick="applyPopup()"]').click();
        await loc('[onclick="resetAllFilters()"]').click();
        await loc('[aria-controls="popup-seongwu"]').click();
        assert.equal(await loc('#search-seongwu').inputValue(),'');
        assert.equal(await loc('#list-seongwu .item-label:visible').count(),2);
        await page.keyboard.press('Escape');
        await loc('#favoriteFilter').selectOption('*');
        assert.equal(await page.evaluate('filteredData.length'),70);
        await loc('#favoriteFilter').selectOption('');
        assert.equal(await page.evaluate('filteredData.length'),100);
        await loc('[aria-controls="popup-date"]').click();
        await loc('#date-start').fill('2026-12-01');
        await loc('#date-end').fill('2026-12-01');
        await loc('#popup-date').getByRole('button',{name:'적용',exact:true}).click();
        assert.equal(await page.evaluate('filteredData.length'),100);
        assert(await loc('[aria-controls="popup-date"]').evaluate(e=>e.classList.contains('filter-active')));
        await loc('[aria-controls="popup-date"]').click();
        await loc('#date-start').fill('2026-12-02');
        await loc('#popup-date').getByRole('button',{name:'적용',exact:true}).click();
        assert.match(await loc('#date-range-status').textContent(),/늦을 수 없습니다/);
        await loc('#date-end').fill('2026-12-02');
        await loc('#popup-date').getByRole('button',{name:'적용',exact:true}).click();
        assert.equal(await page.evaluate('filteredData.length'),0);
        await loc('[aria-controls="popup-date"]').click();
        await loc('#popup-date').getByRole('button',{name:'범위 해제',exact:true}).click();
        assert.equal(await page.evaluate('filteredData.length'),100);
        const actor=loc('.actor-column'), original=(await actor.boundingBox()).width;
        const stableWidth=async()=>assert(Math.abs((await actor.boundingBox()).width-original)<1);
        assert(original>=199&&original<=201, String(original));
        assert((await loc('.title-cell').first().boundingBox()).width>original);
        const initialRows=await loc('.actor-cell').count(), initialHeight=(await loc('.actor-cell').first().boundingBox()).height;
        const color=()=>loc('body').evaluate(e=>getComputedStyle(e).backgroundColor);
        const initialColor=await color();
        await loc('#themeToggle').click();
        assert.equal(await loc('html').getAttribute('data-theme'),'dark');
        assert.equal(await color(),'rgb(13, 17, 23)');
        assert.equal(await loc('.actor-cell').count(),initialRows);
        await stableWidth();
        assert(Math.abs((await loc('.actor-cell').first().boundingBox()).height-initialHeight)<1);
        if (managed) {
            await page.waitForFunction('window.mockDark === true && !document.getElementById("themeToggle").disabled');
            await page.evaluate('applyTheme("light")');
            await page.evaluate('initTheme()');
            assert.equal(await loc('html').getAttribute('data-theme'),'dark');
        }
        await loc('#themeToggle').click();
        assert.equal(await color(),initialColor);
        await page.evaluate('renderNextBatch()');
        assert.equal(await loc('#loadStatus').innerText(),'모든 항목을 불러왔습니다.');
        async function checkTop() {
            await page.evaluate(()=>window.scrollTo(0,650));
            await loc('#backToTop').waitFor({state:'visible',timeout:3000});
            await loc('#backToTop').click();
            await page.waitForFunction(()=>window.scrollY===0 && document.getElementById('backToTop').hidden);
        }
        await checkTop();
        await stableWidth();
        const last=loc('.actor-cell').last();
        const result=await last.evaluate(e=>({width:e.clientWidth,scroll:e.scrollWidth,wrap:getComputedStyle(e).whiteSpace}));
        assert(result.scroll>result.width&&result.wrap==='nowrap',JSON.stringify(result));
        assert.equal(await last.getAttribute('title'),longName);
        assert.equal(await last.textContent(),longName);
        assert.equal(await last.evaluate(e=>getComputedStyle(e).textOverflow),'ellipsis');
        assert.equal(await loc('.actor-measure').count(),0);
        await loc('#globalSearch').fill('title 90'); await page.evaluate('triggerSearch()');
        await stableWidth();
        await page.setViewportSize({width:1024,height:700});
        await stableWidth();
        assert(await loc('#favoriteColumn').isVisible());
        assert.equal(await loc('#favoriteSave').isVisible(),managed);
        const linkFilter=loc('[aria-controls="popup-link"]');
        await linkFilter.scrollIntoViewIfNeeded();
        await page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
        await linkFilter.click();
        const popup=loc('#popup-link');
        assert(await popup.isVisible());
        const rect=await popup.boundingBox();
        assert(rect.x>=0&&rect.x+rect.width<=1024&&rect.y>=0&&rect.y+rect.height<=700,JSON.stringify(rect));
        await page.keyboard.press('Escape');
        assert(!await popup.isVisible());
        for (const theme of ['light','dark']) {
            if ((await loc('html').getAttribute('data-theme')||'light')!==theme) await loc('#themeToggle').click();
            for (const [modalId,label] of [['downloadModal','MEGA (1)'],['telegramModal','Telegram (1)']]) {
                const trigger=page.getByRole('button',{name:label,exact:true}).first();
                await trigger.click();
                const modal=loc('#'+modalId);
                assert(await modal.isVisible());
                assert.notEqual(await loc('#archive-main').getAttribute('inert'),null);
                assert.equal(await modal.locator('.link-history-caption').count(),Number(managed));
                assert(await modal.locator('.modal-history-status').isHidden());
                assert.equal(await modal.locator('.link-modal-row').count(),1);
                assert.equal(await modal.locator('.link-file-icon svg').count(),1);
                assert.equal(await modal.locator('.link-modal-actions a.neutral-button').count(),modalId==='downloadModal'?1:2);
                const info=await modal.locator('.link-file-info').boundingBox(), actions=await modal.locator('.link-modal-actions').boundingBox();
                assert(info.x+info.width<=actions.x+1,JSON.stringify({info,actions}));
                assert(await modal.locator('.modal-broadcast-title').textContent());
                assert((await modal.locator('.modal-broadcast .text-xs').textContent()).includes('파일 1개'));
                assert(await modal.evaluate(e=>e.contains(document.activeElement)));
                await page.keyboard.press('Shift+Tab');
                assert(await modal.evaluate(e=>e.contains(document.activeElement)));
                await page.keyboard.press('Escape');
                assert(!await modal.isVisible());
                assert.equal(await loc('#archive-main').getAttribute('inert'),null);
                assert(await trigger.evaluate(e=>e===document.activeElement));
            }
        }
        if (managed) {
            await page.evaluate('openDownloadModal(0)');
            for (const [history, expected] of [[[{key:'mega:file:x',count:2,first_open:100,last_open:200}],'열람 2회'],[[{key:'mega:file:x',count:1,first_open:100,last_open:100}],'열람 1회'],[[],'미열람']]) {
                await page.evaluate(h=>{window.mockHistory=h;},history);
                await page.waitForFunction(text=>document.querySelector('#downloadModal .link-history-caption').textContent===text,expected,{timeout:6000});
            }
            await page.keyboard.press('Escape');
        }
        for (const width of [320,360,390,430,844,960]) {
            await page.setViewportSize({width,height:width>430?390:760});
            assert(await loc('#filterButton').isVisible());
            assert.equal(await loc('#tableBody tr').count(),1);
            assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth), 'overflow '+width);
            assert.equal(await loc('#globalSearch').inputValue(),'title 90');
        }
        await page.setViewportSize({width:360,height:500});
        await loc('#filterButton').click();
        await loc('#koreanTitleFilter').selectOption('include');
        await loc('#chk-has-link').uncheck();
        await loc('#chk-has-telegram').uncheck();
        await page.keyboard.press('Escape');
        assert.equal(await loc('#koreanTitleFilter').inputValue(),'all');
        assert(await loc('#chk-has-link').isChecked());
        assert(await loc('#chk-has-telegram').isChecked());
        assert.equal(await loc('#filterButton').textContent(), '필터');
        await loc('#filterButton').click();
        await loc('#koreanTitleFilter').selectOption('include');
        await loc('#chk-has-link').uncheck();
        await loc('#chk-has-telegram').uncheck();
        await loc('#optionsSheet footer button:last-child').click();
        assert.equal(await loc('#filterButton').textContent(), '필터 (2)');
        assert.equal(await loc('#tableBody tr').count(),0);
        await loc('#filterButton').click();
        await loc('#clearSheet').click();
        await loc('#optionsSheet footer button:last-child').click();
        assert.equal(await loc('#filterButton').textContent(), '필터');
        await loc('#sortButton').click();
        await loc('#sortChoice').selectOption('sw desc');
        await loc('#optionsSheet footer button:last-child').click();
        await page.setViewportSize({width:1280,height:800});
        await stableWidth();
        assert.equal(await page.evaluate('currentSort'),'sw desc');
        await page.setViewportSize({width:360,height:500});
        await loc('#searchModeBtn').click();
        assert.equal(await page.evaluate('searchMode'), 'OR');
        await loc('[onclick="resetAllFilters()"]').click();
        assert.equal(await page.evaluate('searchMode'), 'AND');
        assert.equal(await loc('#modeText').innerText(), 'AND (모두 포함)');
        assert.equal(await loc('#tableBody tr').count(),50);
        await checkTop();
        for (const [modalId,opener] of [['downloadModal','openDownloadModal'],['telegramModal','openTelegramModal']]) {
            await page.evaluate(opener+'(0)');
            const modal=loc('#'+modalId);
            for (const selector of ['.link-modal-row','.link-modal-actions','.modal-footer']) {
                const r=await modal.locator(selector).boundingBox();
                assert(r.x>=0&&r.x+r.width<=360,JSON.stringify(r));
            }
            assert(await modal.locator('.modal-footer button').isVisible());
            for (const link of await modal.locator('.link-modal-actions a').all()) {
                assert(await link.evaluate(el => {
                    const range = document.createRange();
                    range.selectNodeContents(el);
                    const text = range.getBoundingClientRect(), box = el.getBoundingClientRect();
                    return box.height <= 38 && Math.abs(text.top + text.bottom - box.top - box.bottom) <= 4;
                }), modalId + ' link alignment');
            }
            await page.keyboard.press('Escape');
        }
        for (const width of [320,390,430,844]) {
            await page.setViewportSize({width,height:width===844?390:780});
            assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
            assert.equal(await loc('#tableBody tr').count(),50);
            assert.equal(await loc('.favorite-star').first().isDisabled(),!managed);
            await loc('#filterButton').click();
            await loc('#search-seongwu').fill('짧은');
            await loc('#search-seongwu').press('End');
            assert.equal(await loc('#list-seongwu .item-label:visible').count(),1);
            await loc('#optionsSheet .date-presets button').first().click();
            assert(await loc('#optionsSheet').isVisible());
            await page.keyboard.press('Escape');
            assert.equal(await loc('#date-start').inputValue(),'');
            assert(await loc('#filterButton').evaluate(e=>e===document.activeElement));
        }
        await page.setViewportSize({width:760,height:700});
        await page.evaluate('openTelegramModal(0)');
        const p=await page.evaluate(()=>{
            let opened, target, detached;
            let popup={opener:window,location:{replace(url){target=url;detached=popup.opener===null;}},close(){}};
            window.open=(...args)=>{opened=args;return popup;};
            let event=new MouseEvent('click',{button:0,bubbles:true,cancelable:true});
            document.querySelector('#telegramLinkContainer a[target="_blank"]').dispatchEvent(event);
            let blockedEvent=new MouseEvent('click',{button:0,bubbles:true,cancelable:true});
            window.open=()=>null;
            openTelegramPopup(blockedEvent,'https://web.telegram.org/k/');
            return {opened,target,detached,prevented:event.defaultPrevented,blocked:blockedEvent.defaultPrevented};
        });
        assert(p.opened[0]==='about:blank'&&p.opened[2].includes('width=900,height=700'),JSON.stringify(p));
        assert(p.target.startsWith('https://web.telegram.org/k/#?tgaddr=')&&p.detached&&p.prevented&&!p.blocked,JSON.stringify(p));
        console.log(`PASS: managed=${managed}, actor width=${original.toFixed(0)}px, batch/filter/resize, tooltip, themes, modal focus, popup and fallback`);
    } finally { await page.close(); }
}
(async()=>{
    const browser=await chromium.launch({headless:true,args:['--no-sandbox'],...(process.env.CHROMIUM_PATH?{executablePath:process.env.CHROMIUM_PATH}:{})});
    try { for (const managed of [false,true]) await check(browser,managed); }
    finally { await browser.close(); }
})().catch(error=>{console.error(error);process.exitCode=1;});
