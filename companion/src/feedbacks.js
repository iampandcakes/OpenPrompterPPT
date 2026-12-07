// Button lights: each feedback is true or false from OpenPrompterPPT's status.

const GREEN = 0x00a000
const RED = 0xc00000
const AMBER = 0xd08000
const BLUE = 0x0050c0
const WHITE = 0xffffff
const BLACK = 0x000000

/** Returns the feedback ids, so they can all be re-checked at once. */
export function UpdateFeedbacks(self) {
	const live = () => self.connected
	const s = () => self.state

	const simple = (name, description, test, bgcolor, color = WHITE) => ({
		name,
		description,
		type: 'boolean',
		defaultStyle: { bgcolor, color },
		options: [],
		callback: () => live() && !!test(s()),
	})

	const definitions = {
		connected: simple('Connected to OpenPrompterPPT', 'OpenPrompterPPT is replying', () => true, GREEN),
		disconnected: {
			name: 'Not connected to OpenPrompterPPT',
			description: 'No reply from OpenPrompterPPT',
			type: 'boolean',
			defaultStyle: { bgcolor: RED, color: WHITE },
			options: [],
			callback: () => !live(),
		},
		playing: simple('Scrolling: playing', 'The notes are scrolling', (x) => x.playing, GREEN),
		paused: simple('Scrolling: paused', 'The notes are not scrolling', (x) => !x.playing, RED),
		speed_is: {
			name: 'Scrolling: speed is',
			type: 'boolean',
			defaultStyle: { bgcolor: BLUE, color: WHITE },
			options: [{ id: 'speed', type: 'number', label: 'Speed', default: 8, min: 1, max: 30 }],
			callback: (fb) => live() && Number(s().speed) === Number(fb.options.speed),
		},
		powerpoint_ok: simple(
			'PowerPoint: connected',
			'PowerPoint is open with a presentation',
			(x) => x.connection === 'ok',
			GREEN,
		),
		powerpoint_problem: simple(
			'PowerPoint: problem',
			'PowerPoint is closed, has no deck open, or stopped replying (not while a script is open)',
			(x) => x.mode !== 'document' && x.connection !== 'ok',
			RED,
		),
		powerpoint_focus: simple(
			'PowerPoint: in focus',
			'PowerPoint is the window in focus, so a clicker would reach it',
			(x) => x.pptFocused,
			GREEN,
		),
		powerpoint_not_focus: simple(
			'PowerPoint: not in focus',
			'Another window is in focus, so a clicker may not reach PowerPoint (not while a script is open)',
			(x) => x.mode !== 'document' && !x.pptFocused,
			AMBER,
			BLACK,
		),
		slideshow: simple(
			'PowerPoint: in slideshow',
			'PowerPoint is showing the slideshow',
			(x) => x.mode === 'show',
			GREEN,
		),
		last_slide: simple(
			'PowerPoint: on the last slide',
			'The current slide is the last one',
			(x) => Number(x.total) > 0 && Number(x.slide) >= Number(x.total),
			AMBER,
			BLACK,
		),
		slide_is: {
			name: 'PowerPoint: slide is',
			type: 'boolean',
			defaultStyle: { bgcolor: BLUE, color: WHITE },
			options: [{ id: 'slide', type: 'number', label: 'Slide number', default: 1, min: 1, max: 9999 }],
			callback: (fb) => live() && Number(s().slide) === Number(fb.options.slide),
		},
		builds_left: simple(
			'PowerPoint: builds left on this slide',
			'The next click runs a build rather than moving to the next slide',
			(x) => Number(x.buildsTotal) > Number(x.builds),
			AMBER,
			BLACK,
		),
		document_open: simple(
			'Script: a Word or PDF script is open',
			'A script is shown in place of PowerPoint notes',
			(x) => x.mode === 'document',
			GREEN,
		),
		video_playing: simple(
			'Video: playing',
			'A video on the slide is playing',
			(x) => x.videoPresent && x.videoPlaying,
			GREEN,
		),
		voice_listening: simple(
			'Voice follow: listening',
			'Voice follow is on and not paused',
			(x) => x.voiceFollow && !x.voicePaused,
			GREEN,
		),
		voice_paused: simple(
			'Voice follow: paused',
			'Voice follow is turned on in settings but paused',
			(x) => x.voiceFollow && x.voicePaused,
			RED,
		),
		voice_unsure: simple(
			'Voice follow: lost its place',
			'Voice follow is unsure where the speaker is',
			(x) => x.voiceFollow && !x.voicePaused && x.followState === 'unsure',
			AMBER,
			BLACK,
		),
		on_top: simple('Window: keep on top is on', '', (x) => x.onTop, GREEN),
		fullscreen: simple('Window: full screen is on', '', (x) => x.fullscreen, GREEN),
		bar: simple('Window: top bar shown', '', (x) => x.bar, GREEN),
		settings_open: simple('Window: settings open', '', (x) => x.settingsOpen, AMBER, BLACK),
		preset_is: {
			name: 'Preset: loaded preset is',
			description: 'The loaded preset has this name (not case sensitive)',
			type: 'boolean',
			defaultStyle: { bgcolor: GREEN, color: WHITE },
			options: [{ id: 'name', type: 'textinput', label: 'Preset name', default: '' }],
			callback: (fb) =>
				live() &&
				String(s().preset || '')
					.trim()
					.toLowerCase() ===
					String(fb.options.name || '')
						.trim()
						.toLowerCase(),
		},
	}

	self.setFeedbackDefinitions(definitions)
	return Object.keys(definitions)
}
