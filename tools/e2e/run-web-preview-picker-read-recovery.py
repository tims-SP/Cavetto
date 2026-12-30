#!/usr/bin/env python3
"""Real Chromium projectPicker read recovery; synthetic bridge, no full Preview."""
import argparse
import hashlib
import json
from pathlib import Path
import re

from playwright.sync_api import sync_playwright


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', type=Path, required=True, help='New private evidence directory')
    parser.add_argument('--executable', default='/usr/bin/chromium')
    args = parser.parse_args()
    args.out.mkdir(mode=0o700, parents=True, exist_ok=False)
    root = Path(__file__).resolve().parents[2]
    source = (root / 'platforms/web/cavetto-local-file.js').read_bytes()
    runtime = (root / 'platforms/web/cavetto-web-runtime.html').read_text()
    dialog = re.search(r'<dialog id="cavetto-picker-dialog".*?</dialog>', runtime, re.S)
    assert dialog, 'Missing real recipient dialog'
    html = '<!doctype html><title>Project picker read recovery</title>' + dialog.group()
    report = {'scope': __doc__, 'source_sha256': hashlib.sha256(source).hexdigest(),
              'cases': [], 'status': 'RUNNING'}

    def save():
        (args.out / 'report.json').write_text(json.dumps(report, indent=2) + '\n')

    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.executable, headless=True,
                                              args=['--no-sandbox'])
        report['browser'] = browser.version
        try:
            for fault in ('late-resolve', 'late-reject', 'io-error'):
                context = browser.new_context()
                context.tracing.start(screenshots=True, snapshots=True, sources=True)

                def serve(route):
                    if route.request.url == 'http://127.0.0.1:18881/local-file.js':
                        route.fulfill(content_type='application/javascript', body=source)
                    elif route.request.url == 'http://127.0.0.1:18881/':
                        route.fulfill(content_type='text/html', body=html)
                    else:
                        route.abort()

                context.route('**/*', serve)
                page = context.new_page()
                page.set_default_timeout(12000)
                errors = []
                page.on('pageerror', lambda error: errors.append(str(error)))
                try:
                    page.goto('http://127.0.0.1:18881/')
                    page.evaluate('''async fault => {
                      const {projectPicker} = await import('/local-file.js');
                      window.calls = []; window.wakes = 0; window.readStarted = false;
                      const read = File.prototype.arrayBuffer;
                      File.prototype.arrayBuffer = function(...args) {
                        if (this.name !== 'fault.xml') return read.apply(this, args);
                        window.readStarted = true; window.startedAt = performance.now();
                        if (fault === 'io-error') return Promise.reject(new Error('synthetic read failure'));
                        return new Promise((resolve, reject) => {
                          window.releaseLate = async () => {
                            if (fault === 'late-reject') reject(new Error('synthetic late failure'));
                            else resolve(await read.apply(this, args));
                          };
                        });
                      };
                      window.controller = new AbortController();
                      window.picker = projectPicker('org.example.recovery', async (request, signal) => {
                        calls.push({action:request.action, id:request.requestId});
                        signal.throwIfAborted();
                        return {ok:true};
                      }, () => wakes++, controller.signal);
                      window.start = id => picker.accept(JSON.stringify({picker:{kind:'feed', requestId:id}}));
                    }''', fault)

                    def select(request_id, name, content):
                        page.evaluate('start', request_id)
                        with page.expect_file_chooser() as chooser:
                            page.locator('#cavetto-picker-open').click()
                        chooser.value.set_files({'name': name, 'mimeType': 'text/xml', 'buffer': content})

                    select(1, 'fault.xml', b'<rss>late old bytes</rss>')
                    page.wait_for_function('readStarted && wakes === 1')
                    first = page.evaluate('''() => ({reply:picker.next(), extra:picker.next() ?? null,
                      elapsedMs:performance.now()-startedAt, calls:[...calls], wakes})''')
                    expected = 'IO_ERROR' if fault == 'io-error' else 'TIMEOUT'
                    assert first['reply'] == {'type': 'file.picker', 'requestId': 1,
                                              'result': {'ok': False, 'code': expected}}, first
                    assert first['extra'] is None
                    assert first['calls'] == [{'action': 'begin', 'id': 1}, {'action': 'cancel', 'id': 1}]
                    if fault != 'io-error':
                        assert 6000 <= first['elapsedMs'] < 11500, first
                    select(2, 'fresh.xml', b'<rss>fresh</rss>')
                    page.wait_for_function('wakes === 2')
                    second = page.evaluate('picker.next()')
                    assert second == {'type': 'file.picker', 'requestId': 2,
                                      'result': {'ok': True, 'text': '<rss>fresh</rss>'}}, second
                    if fault != 'io-error':
                        page.evaluate('releaseLate()')
                    page.evaluate('() => new Promise(resolve => setTimeout(resolve, 100))')
                    after = page.evaluate('''() => ({reply:picker.next() ?? null, wakes, calls:[...calls]})''')
                    assert after == {'reply': None, 'wakes': 2, 'calls': [
                        {'action': 'begin', 'id': 1}, {'action': 'cancel', 'id': 1},
                        {'action': 'begin', 'id': 2}, {'action': 'finish', 'id': 2}]}, after
                    assert not errors, errors
                    report['cases'].append({'fault': fault, 'first': first, 'second': second,
                                            'after': after, 'status': 'PASS'})
                    save()
                    page.evaluate('controller.abort()')
                except Exception as error:
                    report.update(status='FAIL', failed_case=fault, error=str(error))
                    page.screenshot(path=str(args.out / (fault + '-failure.png')))
                    save()
                    raise
                finally:
                    context.tracing.stop(path=str(args.out / (fault + '-trace.zip')))
                    context.close()
            report['status'] = 'PASS'
            save()
            print(json.dumps({'status': report['status'], 'cases': len(report['cases']),
                              'browser': report['browser']}))
        finally:
            browser.close()


if __name__ == '__main__':
    main()
