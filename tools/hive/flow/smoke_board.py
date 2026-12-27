"""Real Chromium, offline file or isolated HTML fixture, and a compact viewport."""
from playwright.sync_api import sync_playwright
from graph import I
import json,os
def smoke(path=I.parent/'flow-board.html',folder=I/'logs',*,html=None):
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=os.environ.get('CAVETTO_CHROME','/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'))
        for width,height in [(1360,910),(390,844)]:
            page=browser.new_page(viewport=dict(width=width,height=height),offline=True)
            errors=[];network=[]
            page.on('pageerror',lambda e:errors.append(str(e)[:80]))
            page.on('request',lambda r:network.append(r.url.split(':')[0]) if not r.url.startswith('file:') else None)
            page.set_default_timeout(5000)
            if html is None:page.goto(path.resolve().as_uri())
            else:page.set_content(html)
            assert page.locator('.entry').count()>0,errors
            snapshot=json.loads(page.locator('#payload').text_content())
            assert page.locator('#slots .on').count()==snapshot['active']
            roles=snapshot.get('active_by_role')
            if roles:
                assert page.locator('#roles span').all_text_contents()==[
                    '开发 '+str(roles['development']),'验证 '+str(roles['verification']),
                    '复核 '+str(roles['review']),'其他 '+str(roles['other'])]
            else:assert page.locator('#roles').inner_text()=='角色分项未记录'
            pending=sum(n['state'] not in ('done','stale') for g in snapshot['groups'] for n in g['nodes'])
            assert int(page.locator('#live').inner_text())==pending
            assert page.evaluate('document.documentElement.scrollWidth<=innerWidth')
            page.screenshot(path=folder/f'flow-board-{width}.png')
            page.locator('#inbox').click()
            page.locator('#filter').select_option('platform')
            page.locator('#query').fill('assess-surfaces-4f49')
            assert page.locator('.entry').count()==1
            assert 'Windows cmd.exe' in page.locator('#detail').inner_text()
            assert page.evaluate('document.documentElement.scrollWidth<=innerWidth')
            page.screenshot(path=folder/f'flow-inbox-{width}.png')
            page.locator('#detail').get_by_text('surfaces-4f49',exact=True).click()
            assert page.locator('#runs').get_attribute('aria-pressed')=='true'
            page.locator('#inbox').click()
            page.locator('#filter').select_option('history')
            page.locator('#query').fill('preview-q2')
            assert page.locator('.entry').count()>=1
            page.get_by_role('button',name='产品待办').click()
            assert page.locator('.entry').count()==int(page.locator('#tasks').inner_text())
            page.locator('#filter').select_option('ready')
            n=page.locator('.entry').count()
            assert 0<n<=int(page.locator('#tasks').inner_text())
            page.locator('#query').fill('M5-CATALOG')
            assert page.locator('.entry').count()==1
            assert page.get_by_text('验收',exact=True).is_visible()
            page.get_by_role('button',name='本地交付').click()
            assert page.locator('.entry').count()==int(page.locator('#commits').inner_text())
            page.locator('#runs').click()
            page.locator('#query').fill('windows_launcher/device')
            page.locator('.entry').first.click()
            page.locator('button.task').first.click()
            assert page.locator('.extra:visible').count()==1
            assert 'Windows cmd.exe' in page.locator('.extra:visible').inner_text()
            assert page.evaluate('document.documentElement.scrollWidth<=innerWidth')
            page.locator('#query').fill('absent-no-such-case')
            assert page.locator('.entry').count()==0
            page.locator('#reset').click()
            page.locator('#filter').select_option('priority')
            assert page.locator('.entry').count()>0
            assert not errors and not network,(errors,network)
            print(width,height,'passed',n,'ready','no external requests')
            page.close()
        browser.close()
if __name__=='__main__':smoke()
