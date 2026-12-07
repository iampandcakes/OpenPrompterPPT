import { test } from 'node:test'
import assert from 'node:assert/strict'
import { encodeMessage, decodeMessage } from '../src/osc.js'
import { variableValuesFrom } from '../src/variables.js'

test('encodes a message with no arguments the OSC way', () => {
	const bytes = encodeMessage('/prompter/play')
	// "/prompter/play" is 14 bytes, padded to 16; "," padded to 4.
	assert.equal(bytes.length, 20)
	assert.equal(bytes.toString('utf8', 0, 14), '/prompter/play')
	assert.equal(bytes[16], 0x2c)
})

test('round-trips int, float and string arguments', () => {
	const bytes = encodeMessage('/prompter/speed', [
		{ type: 'i', value: 12 },
		{ type: 'f', value: 1.5 },
		{ type: 's', value: 'héllo' },
	])
	const message = decodeMessage(bytes)
	assert.equal(message.address, '/prompter/speed')
	assert.deepEqual(message.args, [12, 1.5, 'héllo'])
})

test('reads a status reply and turns it into variables', () => {
	const json = JSON.stringify({ playing: true, speed: 9, slide: 3, total: 12, builds: 1, buildsTotal: 4, mode: 'show' })
	const message = decodeMessage(encodeMessage('/opppt/status', [{ type: 's', value: json }]))
	const values = variableValuesFrom(JSON.parse(message.args[0]), true)
	assert.equal(values.scrolling, 'PLAYING')
	assert.equal(values.slide_text, '3 / 12')
	assert.equal(values.slides_remaining, 9)
	assert.equal(values.builds_remaining, 3)
	assert.equal(values.mode, 'SLIDESHOW')
})

test('PowerPoint status adds EDIT MODE only outside a slideshow', () => {
	assert.equal(variableValuesFrom({ connection: 'ok', mode: 'show' }, true).powerpoint_status, 'CONNECTED')
	assert.equal(variableValuesFrom({ connection: 'ok', mode: 'edit' }, true).powerpoint_status, 'CONNECTED\nEDIT MODE')
	assert.equal(variableValuesFrom({ connection: 'noDeck', mode: '' }, true).powerpoint_status, 'NO DECK OPEN')
	assert.equal(variableValuesFrom({ connection: 'ok', mode: 'document' }, true).powerpoint_status, 'DOCUMENT')
})

test('ignores junk', () => {
	assert.equal(decodeMessage(Buffer.from('hello')), null)
	assert.equal(decodeMessage(Buffer.alloc(0)), null)
})

test('script variables show the open document and what the button does next', () => {
	const open = variableValuesFrom({ connection: 'ok', mode: 'document', document: 'Talk.docx' }, true)
	assert.equal(open.document, 'TALK.DOCX')
	assert.equal(open.document_toggle, 'BACK TO\nPOWERPOINT')
	const closed = variableValuesFrom({ connection: 'ok', mode: 'show', document: '' }, true)
	assert.equal(closed.document, '')
	assert.equal(closed.document_toggle, 'OPEN\nSCRIPT')
})
