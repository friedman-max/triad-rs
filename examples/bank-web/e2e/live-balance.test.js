// The balance is the live Balance query (a projection), not the aggregate view. Each tab holds
// one live stream that carries the balance and the account view together.
const test = require('node:test');
const assert = require('node:assert/strict');
const { expectText, openAccount, submit, withBrowser } = require('./lib');

test('two tabs show the projected balance over one live stream each', () =>
  withBrowser('live-balance', async (open) => {
    const path = `/accounts/live-${Date.now()}`;
    const streams = [];
    const tab = () =>
      open(path, (page) => {
        const mine = [];
        streams.push(mine);
        page.on('request', (r) => {
          if (new URL(r.url()).pathname.endsWith('/live')) mine.push(r.url());
        });
      });
    const a = await tab();
    const b = await tab();

    await openAccount(a, 'ada', 0);
    await expectText(a, '[data-query=Balance] .amount', '$0.00');
    await expectText(b, '[data-query=Balance] .amount', '$0.00');

    await submit(a, 'Deposit', 2500);
    await expectText(a, '[data-query=Balance] .amount', '$25.00');
    await expectText(b, '[data-query=Balance] .amount', '$25.00');

    assert.deepEqual([...a.errors, ...b.errors], [], 'no browser errors');
    for (const mine of streams) {
      assert.equal(mine.length, 1, `each tab opens one live stream, got ${JSON.stringify(mine)}`);
      assert.match(mine[0], /\/_triad\/web\/live\?s=/);
    }
  }));
