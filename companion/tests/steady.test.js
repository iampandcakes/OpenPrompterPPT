// The brief "no deck" while a slideshow closes should not reach the buttons.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { SteadyStatus, HOLD_MS } from '../src/steady.js'

function setup() {
	const shown = []
	let pending = null
	const timers = {
		setTimeout: (fn) => (pending = fn),
		clearTimeout: () => (pending = null),
	}
	const steady = new SteadyStatus((s) => shown.push(s), timers)
	return { steady, shown, runTimer: () => pending?.(), hasTimer: () => !!pending }
}

test('a split-second no deck while leaving a slideshow does not show', () => {
	const { steady, shown, hasTimer } = setup()
	steady.update({ connection: 'ok', mode: 'show', slide: 3, playing: false })
	steady.update({ connection: 'noDeck', mode: '', slide: 0, playing: true })
	assert.equal(shown.at(-1).connection, 'ok', 'link held')
	assert.equal(shown.at(-1).slide, 3, 'slide held')
	assert.equal(shown.at(-1).playing, true, 'other status still updates')
	steady.update({ connection: 'ok', mode: 'edit', slide: 3 })
	assert.equal(hasTimer(), false)
	assert.deepEqual(
		shown.map((s) => s.connection),
		['ok', 'ok', 'ok'],
	)
	assert.equal(shown.at(-1).mode, 'edit')
})

test(`a real problem shows after ${HOLD_MS} ms`, () => {
	const { steady, shown, runTimer } = setup()
	steady.update({ connection: 'ok', mode: 'edit', slide: 1 })
	steady.update({ connection: 'notRunning', mode: '', slide: 0 })
	steady.update({ connection: 'notRunning', mode: '', slide: 0, speed: 4 })
	assert.equal(shown.at(-1).connection, 'ok')
	runTimer()
	assert.equal(shown.at(-1).connection, 'notRunning')
	assert.equal(shown.at(-1).speed, 4, 'latest status shown')
})

test('problems with no working link before show straight away', () => {
	const { steady, shown, hasTimer } = setup()
	steady.update({ connection: 'notRunning' })
	assert.equal(shown.at(-1).connection, 'notRunning')
	steady.update({ connection: 'noDeck' })
	assert.equal(shown.at(-1).connection, 'noDeck')
	assert.equal(hasTimer(), false)
})
