// Runs the action, feedback, variable and preset setup against a stand-in
// for Companion, and checks every preset only uses things that exist.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { UpdateActions } from '../src/actions.js'
import { UpdateFeedbacks } from '../src/feedbacks.js'
import { UpdateVariableDefinitions } from '../src/variables.js'
import { UpdatePresets, presetConfigFields } from '../src/presets.js'
import { ICONS } from '../src/icons.js'

function fakeSelf() {
	const self = { label: 'opppt', state: {}, connected: false, sent: [] }
	self.setActionDefinitions = (d) => (self.actions = d)
	self.setFeedbackDefinitions = (d) => (self.feedbacks = d)
	self.setVariableDefinitions = (d) => (self.variables = d)
	self.setPresetDefinitions = (sections, presets) => {
		self.sections = sections
		self.presets = presets
	}
	self.send = (...args) => self.sent.push(args)
	self.log = () => {}
	return self
}

const self = fakeSelf()
UpdateActions(self)
UpdateFeedbacks(self)
UpdateVariableDefinitions(self)
UpdatePresets(self)

test('defines actions, feedbacks, variables and presets', () => {
	assert.ok(Object.keys(self.actions).length >= 15)
	assert.ok(Object.keys(self.feedbacks).length >= 20)
	assert.ok(Object.keys(self.variables).length >= 20)
	assert.ok(Object.keys(self.presets).length >= 30)
})

test('every preset uses real actions, feedbacks, variables and icons', () => {
	for (const [id, preset] of Object.entries(self.presets)) {
		for (const step of preset.steps) {
			for (const a of step.down) assert.ok(self.actions[a.actionId], `${id}: action ${a.actionId}`)
		}
		for (const f of preset.feedbacks) assert.ok(self.feedbacks[f.feedbackId], `${id}: feedback ${f.feedbackId}`)
		for (const [, name] of preset.style.text.matchAll(/\$\(opppt:([a-z_]+)\)/g)) {
			assert.ok(self.variables[name], `${id}: variable ${name}`)
		}
		if ('png64' in preset.style) assert.ok(preset.style.png64?.length > 100, `${id}: icon`)
	}
})

test('every section lists presets that exist', () => {
	for (const section of self.sections) {
		for (const ref of section.definitions) assert.ok(self.presets[ref], `${section.id}: ${ref}`)
	}
})

test('icons are PNG images', () => {
	for (const [name, b64] of Object.entries(ICONS)) {
		const bytes = Buffer.from(b64, 'base64')
		assert.equal(bytes.subarray(1, 4).toString(), 'PNG', name)
	}
})

test('preset buttons send the right OSC commands', async () => {
	self.sent = []
	const run = (presetId) => {
		for (const a of self.presets[presetId].steps[0].down) self.actions[a.actionId].callback({ options: a.options })
	}
	run('scroll_toggle')
	run('next')
	run('preset_3')
	run('voice_off')
	assert.deepEqual(self.sent, [['toggle'], ['next'], ['preset/3'], ['voice', 0]])
})

test('preset colours and labels follow the connection settings', () => {
	const custom = fakeSelf()
	custom.config = { colour_on: 0x123456, colour_button: 0xeeeeee, preset_labels: false }
	UpdatePresets(custom)
	const play = custom.presets.scroll_play
	assert.equal(play.feedbacks[0].style.bgcolor, 0x123456)
	assert.equal(play.style.bgcolor, 0xeeeeee)
	assert.equal(play.style.color & 0xffffff, 0x000000, 'dark text on a light button')
	assert.equal(play.style.color >>> 24, 51, 'text at 80%')
	assert.equal(play.style.text, '', 'plain label removed')
	assert.equal(play.style.png64, ICONS.play)
	assert.ok(custom.presets.speed_display.style.text.includes('$(opppt:speed)'), 'live text kept')

	const ids = presetConfigFields().map((f) => f.id)
	for (const id of ['preset_labels', 'colour_on', 'colour_warning', 'colour_problem']) assert.ok(ids.includes(id), id)
})
