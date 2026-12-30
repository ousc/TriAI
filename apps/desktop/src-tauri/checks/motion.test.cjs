const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')

test('only animate open reviews when both motion preferences allow it', () => {
  const css = fs.readFileSync(__dirname + '/../../src/pages/review/review-motion.css','utf8')
  const guarded = css.split('@media screen and (prefers-reduced-motion: no-preference)')
  assert.equal(guarded.length, 2)
  assert.doesNotMatch(guarded[0], /animation\s*:/)
  for (const selector of ['[data-disclosure][data-state="open"] .tri-diff-fragment > [data-diff]', '.tri-diff-summary', '.tri-review-receipt']) {
    assert.ok(guarded[1].includes(':root:not([data-reduce-motion]) ' + selector))
  }
})
