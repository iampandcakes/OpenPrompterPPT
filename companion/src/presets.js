// Ready-made buttons. Drag them from the Presets tab onto a page.

const WHITE = 0xffffff
const BLACK = 0x000000
const GREY = 0x303030
const GREEN = 0x00a000
const RED = 0xc00000
const AMBER = 0xd08000
const BLUE = 0x0050c0

export function UpdatePresets(self) {
	const v = (name) => `$(${self.label}:${name})`
	const presets = {}
	const sections = []

	// One button: a press runs `actions`; `feedbacks` change how it looks.
	function button(id, name, text, actions, feedbacks = [], bgcolor = GREY, size = '14') {
		presets[id] = {
			type: 'simple',
			name,
			style: { text, size, color: WHITE, bgcolor },
			steps: [{ down: actions, up: [] }],
			feedbacks,
		}
		return id
	}
	const act = (actionId, options = {}) => ({ actionId, options })
	const lit = (feedbackId, bgcolor, color = WHITE, options = {}) => ({
		feedbackId,
		options,
		style: { bgcolor, color },
	})
	function section(id, name, description, ids) {
		sections.push({ id, name, description, definitions: ids })
	}

	section('scrolling', 'Scrolling', 'Play, pause and speed', [
		button(
			'scroll_toggle',
			'Play / pause',
			`${v('scrolling')}\\nSpeed ${v('speed')}`,
			[act('scroll', { mode: 'toggle' })],
			[lit('playing', GREEN), lit('disconnected', BLACK, 0x808080)],
			RED,
		),
		button('scroll_play', 'Play', 'PLAY', [act('scroll', { mode: 'play' })], [lit('playing', GREEN)]),
		button('scroll_pause', 'Pause', 'PAUSE', [act('scroll', { mode: 'pause' })], [lit('paused', RED)]),
		button('speed_faster', 'Faster', `FASTER\\n${v('speed')}`, [act('speed_step', { direction: 'faster' })]),
		button('speed_slower', 'Slower', `SLOWER\\n${v('speed')}`, [act('speed_step', { direction: 'slower' })]),
		button('speed_display', 'Speed (shows the speed)', `SPEED\\n${v('speed')}`, [], [], BLACK, '18'),
		button('nudge_up', 'Nudge up', 'NUDGE\\n▲', [act('nudge', { direction: 'up' })]),
		button('nudge_down', 'Nudge down', 'NUDGE\\n▼', [act('nudge', { direction: 'down' })]),
		button('top', 'Back to the top', 'TOP OF\\nNOTES', [act('top')]),
	])

	section('powerpoint', 'PowerPoint', 'Slides, builds and the PowerPoint link', [
		button(
			'next',
			'Next (click)',
			`NEXT ▶\\n${v('slide_text')}`,
			[act('slide', { direction: 'next' })],
			[lit('last_slide', AMBER, BLACK)],
			BLUE,
		),
		button(
			'previous',
			'Previous (click)',
			`◀ PREV\\n${v('slide_text')}`,
			[act('slide', { direction: 'previous' })],
			[],
			BLUE,
		),
		button('goto_first', 'Go to slide 1', 'GO TO\\nSLIDE 1', [act('goto', { slide: 1 })]),
		button(
			'slide_info',
			'Slide and slides left',
			`SLIDE\\n${v('slide_text')}\\n${v('slides_remaining')} left`,
			[],
			[lit('last_slide', AMBER, BLACK)],
			BLACK,
		),
		button(
			'builds_info',
			'Builds left on this slide',
			`BUILDS\\n${v('builds')} / ${v('builds_total')}`,
			[],
			[lit('builds_left', AMBER, BLACK)],
			BLACK,
		),
		button(
			'ppt_status',
			'PowerPoint link and focus',
			`PPT\\n${v('powerpoint')}\\nFocus ${v('powerpoint_focus')}`,
			[],
			[lit('powerpoint_problem', RED), lit('powerpoint_not_focus', AMBER, BLACK), lit('disconnected', BLACK, 0x808080)],
			GREEN,
			'7',
		),
		button(
			'video_info',
			'Video time left',
			`VIDEO\\n${v('video_remaining')}`,
			[],
			[lit('video_playing', GREEN)],
			BLACK,
		),
	])

	section('voice', 'Voice follow', 'Pause and resume following the speaker', [
		button(
			'voice_toggle',
			'Voice follow on / off',
			`VOICE\\n${v('voice')}`,
			[act('voice', { mode: 'toggle' })],
			[lit('voice_listening', GREEN), lit('voice_unsure', AMBER, BLACK), lit('voice_paused', RED)],
		),
		button(
			'voice_on',
			'Voice follow resume',
			'VOICE\\nON',
			[act('voice', { mode: 'on' })],
			[lit('voice_listening', GREEN)],
		),
		button(
			'voice_off',
			'Voice follow pause',
			'VOICE\\nOFF',
			[act('voice', { mode: 'off' })],
			[lit('voice_paused', RED)],
		),
	])

	section('text', 'Text', 'Text size', [
		button('text_bigger', 'Text bigger', `TEXT +\\n${v('text_size')}`, [act('text_step', { direction: 'bigger' })]),
		button('text_smaller', 'Text smaller', `TEXT -\\n${v('text_size')}`, [act('text_step', { direction: 'smaller' })]),
	])

	const presetButtons = []
	for (let n = 1; n <= 8; n++) {
		presetButtons.push(button(`preset_${n}`, `Load preset ${n}`, `PRESET\\n${n}`, [act('preset', { number: n })]))
	}
	presetButtons.push(button('preset_name', 'Loaded preset name', `${v('preset')}`, [], [], BLACK, 'auto'))
	section('presets', 'Presets', 'Load saved speakers / layouts by their number in the list', presetButtons)

	section('window', 'Window', 'Top bar, keep on top, full screen and settings', [
		button('bar', 'Top bar show / hide', 'TOP\\nBAR', [act('bar')], [lit('bar', GREEN)]),
		button('ontop', 'Keep on top', 'ON\\nTOP', [act('ontop', { mode: 'toggle' })], [lit('on_top', GREEN)]),
		button(
			'fullscreen',
			'Full screen',
			'FULL\\nSCREEN',
			[act('fullscreen', { mode: 'toggle' })],
			[lit('fullscreen', GREEN)],
		),
		button('settings', 'Settings open / close', 'SETTINGS', [act('settings')], [lit('settings_open', AMBER, BLACK)]),
		button(
			'connection',
			'Connection to OpenPrompterPPT',
			`OPPPT\\n${v('connected')}`,
			[],
			[lit('connected', GREEN), lit('disconnected', RED)],
			BLACK,
		),
	])

	self.setPresetDefinitions(sections, presets)
}
