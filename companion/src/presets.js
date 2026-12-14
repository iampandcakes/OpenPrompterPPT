// Ready-made buttons. Drag them from the Presets tab onto a page.
// Each has an icon at the top (from icons.js) and short text below it.

import { ICONS } from './icons.js'

const WHITE = 0xffffff
const BLACK = 0x000000
const DIM = 0x808080

/** Preset colours the connection's settings can change: [label, default]. */
export const PRESET_COLOURS = {
	colour_on: ['On (playing, listening...)', 0x00a000],
	colour_warning: ['Warning (last slide, builds left...)', 0xd08000],
	colour_problem: ['Problem / paused', 0xc00000],
	colour_button: ['Button background', 0x000000],
	colour_ui: ['Window and text size buttons background', 0x303030],
	colour_voice: ['Voice follow buttons background', 0x2a1450],
	colour_presets: ['Preset load buttons background', 0x053c3c],
	colour_slides: ['Next / previous background', 0x0050c0],
	colour_documents: ['Word / PDF script buttons background', 0x4a2c08],
	colour_display: ['Display-only background', 0x000000],
}

/** The settings on the connection's page that change the presets. */
export function presetConfigFields() {
	return [
		{
			type: 'static-text',
			id: 'preset_info',
			width: 12,
			label: 'Preset buttons',
			value:
				'These change the buttons in the Presets tab. Buttons already on a page keep their look: drag them in again to update them.',
		},
		{
			type: 'checkbox',
			id: 'preset_labels',
			label: 'Labels on plain buttons (off: icon only; buttons with live text keep it)',
			width: 12,
			default: true,
		},
		...Object.entries(PRESET_COLOURS).map(([id, [label, value]]) => ({
			type: 'colorpicker',
			id,
			label,
			width: 4,
			default: value,
			returnType: 'number',
		})),
	]
}

/** A colour from the settings, or its default. */
function colour(config, id) {
	const value = config?.[id]
	if (typeof value === 'number' && Number.isFinite(value)) return value & 0xffffff
	if (typeof value === 'string' && /^#?[0-9a-f]{6}$/i.test(value)) return parseInt(value.replace('#', ''), 16)
	return PRESET_COLOURS[id][1]
}

/** Black text on light colours, white on dark ones. */
// How solid button text is (1 = solid). Companion keeps a colour's
// transparency in its top byte, where 0 is solid and 255 is clear.
const TEXT_OPACITY = 0.8
const textAlpha = (color) => ((Math.round(255 * (1 - TEXT_OPACITY)) << 24) | (color & 0xffffff)) >>> 0

function textOn(bgcolor) {
	const r = (bgcolor >> 16) & 255
	const g = (bgcolor >> 8) & 255
	const b = bgcolor & 255
	return textAlpha(0.299 * r + 0.587 * g + 0.114 * b > 150 ? BLACK : WHITE)
}

export function UpdatePresets(self) {
	const GREEN = colour(self.config, 'colour_on')
	const AMBER = colour(self.config, 'colour_warning')
	const RED = colour(self.config, 'colour_problem')
	const PLAIN = colour(self.config, 'colour_button')
	const GREY = colour(self.config, 'colour_ui')
	const PURPLE = colour(self.config, 'colour_voice')
	const TEAL = colour(self.config, 'colour_presets')
	const BLUE = colour(self.config, 'colour_slides')
	const BROWN = colour(self.config, 'colour_documents')
	const SHOW = colour(self.config, 'colour_display')
	const labels = self.config?.preset_labels !== false

	const v = (name) => `$(${self.label}:${name})`
	const presets = {}
	const sections = []

	/**
	 * One button. A press runs `actions`; `feedbacks` change its colours.
	 * With an icon, the text sits underneath it, so keep it to one or two short lines.
	 */
	function button(id, { name, icon, text = '', actions = [], feedbacks = [], bgcolor = PLAIN, size = '14' }) {
		// With labels off, plain labels go and the icon gets bigger. Live text (variables) stays.
		if (icon && !labels && !text.includes('$(')) text = ''
		const style = { text, size, color: textOn(bgcolor), bgcolor }
		if (icon) {
			style.png64 = ICONS[icon]
			style.pngalignment = 'center:center'
			// Text in the middle, over the faint icon.
			style.alignment = 'center:center'
		}
		presets[id] = {
			type: 'simple',
			name,
			style,
			steps: [{ down: actions, up: [] }],
			feedbacks,
		}
		return id
	}
	const act = (actionId, options = {}) => ({ actionId, options })
	const lit = (feedbackId, bgcolor, color = textOn(bgcolor), options = {}) => ({
		feedbackId,
		options,
		style: { bgcolor, color },
	})
	const offline = lit('disconnected', BLACK, DIM)
	function section(id, name, description, ids) {
		sections.push({ id, name, description, definitions: ids })
	}

	section('scrolling', 'Scrolling', 'Play, pause and speed', [
		button('scroll_toggle', {
			name: 'Play / pause (shows state and speed)',
			icon: 'playpause',
			text: `${v('scrolling')} ${v('speed')}`,
			size: 'auto',
			actions: [act('scroll', { mode: 'toggle' })],
			feedbacks: [lit('playing', GREEN), offline],
			bgcolor: RED,
		}),
		button('scroll_play', {
			name: 'Play',
			icon: 'play',
			text: 'PLAY',
			actions: [act('scroll', { mode: 'play' })],
			feedbacks: [lit('playing', GREEN), offline],
		}),
		button('scroll_pause', {
			name: 'Pause',
			icon: 'pause',
			text: 'PAUSE',
			actions: [act('scroll', { mode: 'pause' })],
			feedbacks: [lit('paused', RED), offline],
		}),
		button('speed_faster', {
			name: 'Faster',
			icon: 'faster',
			text: `FASTER ${v('speed')}`,
			size: 'auto',
			actions: [act('speed_step', { direction: 'faster' })],
			feedbacks: [offline],
		}),
		button('speed_slower', {
			name: 'Slower',
			icon: 'slower',
			text: `SLOWER ${v('speed')}`,
			size: 'auto',
			actions: [act('speed_step', { direction: 'slower' })],
			feedbacks: [offline],
		}),
		button('speed_display', {
			name: 'Speed (display only)',
			icon: 'speed',
			text: `SPEED ${v('speed')}`,
			feedbacks: [offline],
			bgcolor: SHOW,
		}),
		button('nudge_up', {
			name: 'Nudge up',
			icon: 'nudge_up',
			text: 'NUDGE UP',
			size: '10',
			actions: [act('nudge', { direction: 'up' })],
			feedbacks: [offline],
		}),
		button('nudge_down', {
			name: 'Nudge down',
			icon: 'nudge_down',
			text: 'NUDGE DOWN',
			size: '10',
			actions: [act('nudge', { direction: 'down' })],
			feedbacks: [offline],
		}),
		button('top', {
			name: 'Back to the top of the notes',
			icon: 'top',
			text: 'TOP',
			actions: [act('top')],
			feedbacks: [offline],
		}),
	])

	section('powerpoint', 'PowerPoint', 'Slides, builds and the PowerPoint link', [
		button('next', {
			name: 'Next (one click, like a clicker)',
			icon: 'next',
			text: `${v('slide_text')}`,
			actions: [act('slide', { direction: 'next' })],
			feedbacks: [lit('last_slide', AMBER), offline],
			bgcolor: BLUE,
		}),
		button('previous', {
			name: 'Previous (one click back)',
			icon: 'previous',
			text: `${v('slide_text')}`,
			actions: [act('slide', { direction: 'previous' })],
			feedbacks: [offline],
			bgcolor: BLUE,
		}),
		button('goto_first', {
			name: 'Go to slide 1',
			icon: 'goto',
			text: 'SLIDE 1',
			actions: [act('goto', { slide: 1 })],
			feedbacks: [lit('slide_is', GREEN, undefined, { slide: 1 }), offline],
		}),
		button('slide_info', {
			name: 'Slide and slides left (display only)',
			text: `${v('slide_text')}\\n${v('slides_remaining')} LEFT`,
			feedbacks: [lit('last_slide', AMBER), offline],
			bgcolor: SHOW,
			size: 'auto',
		}),
		button('builds_info', {
			name: 'Builds on this slide (display only)',
			text: `BUILD ${v('builds')}/${v('builds_total')}`,
			feedbacks: [lit('builds_left', AMBER), offline],
			bgcolor: SHOW,
		}),
		button('ppt_status', {
			name: 'PowerPoint link and focus (display only)',
			text: `${v('powerpoint_status')}`,
			// Shrinks to fit, so CONNECTED and a second EDIT MODE line stay whole.
			size: 'auto',
			// Later feedbacks win, so a problem (red) shows over "not in focus" (amber).
			feedbacks: [lit('powerpoint_not_focus', AMBER), lit('powerpoint_problem', RED), offline],
			bgcolor: GREEN,
		}),
		button('video_info', {
			name: 'Video time left (display only)',
			text: `${v('video_status')}`,
			size: '12',
			feedbacks: [lit('video_playing', GREEN), offline],
			bgcolor: SHOW,
		}),
	])

	const scriptButtons = [
		button('document_toggle', {
			name: 'Script open / close (back to PowerPoint)',
			text: `${v('document_toggle')}`,
			size: 'auto',
			actions: [act('document_toggle')],
			feedbacks: [lit('document_open', GREEN), offline],
			bgcolor: BROWN,
		}),
	]
	for (let n = 1; n <= 3; n++) {
		scriptButtons.push(
			button(`document_recent_${n}`, {
				name: `Open recent script ${n}`,
				text: `RECENT\\n${n}`,
				size: '12',
				actions: [act('document_recent', { number: n })],
				feedbacks: [offline],
				bgcolor: BROWN,
			}),
		)
	}
	scriptButtons.push(
		button('document_close', {
			name: 'Close script, back to PowerPoint',
			text: 'CLOSE\\nSCRIPT',
			size: '12',
			actions: [act('document_close')],
			feedbacks: [offline],
			bgcolor: BROWN,
		}),
		button('document_name', {
			name: 'Open script name (display only)',
			text: `${v('document')}`,
			size: 'auto',
			feedbacks: [lit('document_open', GREEN), offline],
			bgcolor: SHOW,
		}),
	)
	section('scripts', 'Word / PDF scripts', 'Open a recent script, or close it and go back to PowerPoint', scriptButtons)

	section('voice', 'Voice follow', 'Pause and resume following the speaker', [
		button('voice_toggle', {
			name: 'Voice follow on / off (shows state)',
			icon: 'mic',
			text: `${v('voice')}`,
			actions: [act('voice', { mode: 'toggle' })],
			feedbacks: [lit('voice_listening', GREEN), lit('voice_unsure', AMBER), lit('voice_paused', RED), offline],
			bgcolor: PURPLE,
		}),
		button('voice_on', {
			name: 'Voice follow resume',
			icon: 'mic',
			text: 'VOICE ON',
			actions: [act('voice', { mode: 'on' })],
			feedbacks: [lit('voice_listening', GREEN), offline],
			bgcolor: PURPLE,
		}),
		button('voice_off', {
			name: 'Voice follow pause',
			icon: 'mic_off',
			text: 'VOICE OFF',
			actions: [act('voice', { mode: 'off' })],
			feedbacks: [lit('voice_paused', RED), offline],
			bgcolor: PURPLE,
		}),
	])

	section('text', 'Text', 'Text size', [
		button('text_bigger', {
			name: 'Text bigger',
			icon: 'text_bigger',
			text: `${v('text_size')}`,
			actions: [act('text_step', { direction: 'bigger' })],
			feedbacks: [offline],
			bgcolor: GREY,
		}),
		button('text_smaller', {
			name: 'Text smaller',
			icon: 'text_smaller',
			text: `${v('text_size')}`,
			actions: [act('text_step', { direction: 'smaller' })],
			feedbacks: [offline],
			bgcolor: GREY,
		}),
	])

	const presetButtons = []
	for (let n = 1; n <= 10; n++) {
		presetButtons.push(
			button(`preset_${n}`, {
				name: `Load preset ${n}`,
				icon: 'preset',
				text: `PRESET\\n${n}`,
				size: '12',
				actions: [act('preset', { number: n })],
				feedbacks: [offline],
				bgcolor: TEAL,
			}),
		)
	}
	presetButtons.push(
		button('preset_name', {
			name: 'Loaded preset name (display only)',
			text: `${v('preset')}`,
			feedbacks: [offline],
			bgcolor: SHOW,
			size: 'auto',
		}),
	)
	section('presets', 'Presets', 'Load saved speakers / layouts by their number in the list', presetButtons)

	section('window', 'Window', 'Top bar, keep on top, full screen and settings', [
		button('bar', {
			name: 'Top bar show / hide',
			icon: 'bar',
			text: 'TOP BAR',
			actions: [act('bar')],
			feedbacks: [lit('bar', GREEN), offline],
			bgcolor: GREY,
		}),
		button('ontop', {
			name: 'Keep on top',
			icon: 'ontop',
			text: 'ON TOP',
			actions: [act('ontop', { mode: 'toggle' })],
			feedbacks: [lit('on_top', GREEN), offline],
			bgcolor: GREY,
		}),
		button('fullscreen', {
			name: 'Full screen',
			icon: 'fullscreen',
			text: 'FULL',
			actions: [act('fullscreen', { mode: 'toggle' })],
			feedbacks: [lit('fullscreen', GREEN), offline],
			bgcolor: GREY,
		}),
		button('settings', {
			name: 'Settings open / close',
			icon: 'settings',
			text: 'SETTINGS',
			// Fixed sizes wrap it to SETTIN / GS; auto shrinks it to fit, as
			// CONNECTED does on the PowerPoint button.
			size: 'auto',
			actions: [act('settings')],
			feedbacks: [lit('settings_open', AMBER), offline],
			bgcolor: GREY,
		}),
		button('connection', {
			name: 'Connection to OpenPrompterPPT (display only)',
			icon: 'link',
			text: 'OPPPT',
			size: '12',
			feedbacks: [lit('connected', GREEN), lit('disconnected', RED)],
			bgcolor: SHOW,
		}),
	])

	self.setPresetDefinitions(sections, presets)
}
