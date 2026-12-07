// Two windows on one account: open it, deposit, see the balance change in the other window,
// see a business error next to the form, and go into the overdraft.
const test = require('node:test');
const assert = require('node:assert/strict');
const { expectText, openAccount, submit, withBrowser } = require('./lib');

test('a deposit in one window shows in the other, and a refused withdrawal says why', () =>
  withBrowser('smoke', async (open) => {
    const path = `/accounts/e2e-${Date.now()}`;
    const a = await open(path);
    const b = await open(path);

    await openAccount(a, 'ada', 500);
    await expectText(a, '.amount', '$0.00');
    await expectText(b, '.amount', '$0.00');

    await submit(a, 'Deposit', 1234);
    await expectText(b, '.amount', '$12.34');
    // The live patch replaces the form, so poll the field rather than hold one element.
    const deposit = a.locator("form[data-triad-command='Account.Deposit'] input[name=amount_cents]");
    const deadline = Date.now() + 5000;
    let left = await deposit.inputValue();
    while (left !== '' && Date.now() < deadline) {
      await a.waitForTimeout(50);
      left = await deposit.inputValue();
    }
    assert.equal(left, '', 'the deposit input is cleared after the command succeeds');

    await submit(b, 'Withdraw', 999999);
    await expectText(b, '.triad-error', 'insufficient');
    await expectText(a, '.amount', '$12.34');

    await submit(b, 'Withdraw', 1500);
    await expectText(a, '.amount', '-$2.66');
    await expectText(b, '.amount', '-$2.66');

    assert.deepEqual([...a.errors, ...b.errors], [], 'no browser errors');
  }));
