// What Companion buttons can tell OpenPrompterPPT to do.
// Each one becomes an OSC message to /prompter/... (see src-tauri/src/lib.rs).

const onOffToggle = (label) => ({
	id: 'mode',
	type: 'dropdown',
	label,
	default: 'toggle',
	choices: [
		{ id: 'toggle', label: 'Toggle' },
		{ id: 'on', label: 'On' },
		{ id: 'off', label: 'Off' },
	],
})

// For the on/off commands: no argument toggles, 1 is on, 0 is off.
function sendOnOff(self, command, mode) {
	if (mode === 'on') self.send(command, 1)
	else if (mode === 'off') self.send(command, 0)
	else self.send(command)
}

export function UpdateActions(self) {
	self.setActionDefinitions({
		scroll: {
			name: 'Scrolling: play / pause',
			options: [
				{
					id: 'mode',
					type: 'dropdown',
					label: 'Do',
					default: 'toggle',
					choices: [
						{ id: 'toggle', label: 'Play / pause' },
						{ id: 'play', label: 'Play' },
						{ id: 'pause', label: 'Pause' },
					],
				},
			],
			callback: (event) => self.send(String(event.options.mode || 'toggle')),
		},

		speed_step: {
			name: 'Scrolling: faster / slower',
			options: [
				{
					id: 'direction',
					type: 'dropdown',
					label: 'Direction',
					default: 'faster',
					choices: [
						{ id: 'faster', label: 'Faster' },
						{ id: 'slower', label: 'Slower' },
					],
				},
			],
			callback: (event) => self.send(event.options.direction === 'slower' ? 'slower' : 'faster'),
		},

		speed_set: {
			name: 'Scrolling: set speed',
			options: [{ id: 'speed', type: 'number', label: 'Speed (1 to 30)', default: 8, min: 1, max: 30 }],
			callback: (event) => self.send('speed', event.options.speed),
		},

		nudge: {
			name: 'Notes: nudge up / down',
			options: [
				{
					id: 'direction',
					type: 'dropdown',
					label: 'Direction',
					default: 'down',
					choices: [
						{ id: 'up', label: 'Up (back)' },
						{ id: 'down', label: 'Down (forward)' },
					],
				},
			],
			callback: (event) => self.send(event.options.direction === 'up' ? 'up' : 'down'),
		},

		top: {
			name: 'Notes: back to the top',
			options: [],
			callback: () => self.send('top'),
		},

		slide: {
			name: 'PowerPoint: next / previous',
			description: 'Moves on one click, like a clicker (builds first, then the next slide)',
			options: [
				{
					id: 'direction',
					type: 'dropdown',
					label: 'Direction',
					default: 'next',
					choices: [
						{ id: 'next', label: 'Next' },
						{ id: 'previous', label: 'Previous' },
					],
				},
			],
			callback: (event) => self.send(event.options.direction === 'previous' ? 'previous' : 'next'),
		},

		goto: {
			name: 'PowerPoint: go to slide',
			options: [{ id: 'slide', type: 'number', label: 'Slide number', default: 1, min: 1, max: 9999 }],
			callback: (event) => self.send('goto', event.options.slide),
		},

		document_toggle: {
			name: 'Script: open / close (Word or PDF)',
			description: 'Closes the open script and goes back to PowerPoint, or opens the most recent script',
			options: [],
			callback: () => self.send('document/toggle'),
		},

		document_recent: {
			name: 'Script: open a recent one',
			description: 'Opens a script from the Recent list in the Open menu (1 is the newest)',
			options: [{ id: 'number', type: 'number', label: 'Recent number (1 = newest)', default: 1, min: 1, max: 8 }],
			callback: (event) => self.send('document/recent', Math.round(Number(event.options.number) || 1)),
		},

		document_close: {
			name: 'Script: close, back to PowerPoint',
			options: [],
			callback: () => self.send('document/close'),
		},

		voice: {
			name: 'Voice follow: pause / resume',
			options: [onOffToggle('Voice follow')],
			callback: (event) => sendOnOff(self, 'voice', event.options.mode),
		},

		text_step: {
			name: 'Text: bigger / smaller',
			options: [
				{
					id: 'direction',
					type: 'dropdown',
					label: 'Direction',
					default: 'bigger',
					choices: [
						{ id: 'bigger', label: 'Bigger' },
						{ id: 'smaller', label: 'Smaller' },
					],
				},
			],
			callback: (event) => self.send(event.options.direction === 'smaller' ? 'text/smaller' : 'text/bigger'),
		},

		text_size: {
			name: 'Text: set size',
			options: [{ id: 'size', type: 'number', label: 'Size (pixels)', default: 40, min: 8, max: 400 }],
			callback: (event) => self.send('text/size', event.options.size),
		},

		preset: {
			name: 'Preset: load',
			description: 'Loads a saved OpenPrompterPPT preset (speaker) by its number in the list',
			options: [{ id: 'number', type: 'number', label: 'Preset number', default: 1, min: 1, max: 999 }],
			callback: (event) => self.send('preset/' + Math.round(Number(event.options.number) || 1)),
		},

		bar: {
			name: 'Window: show / hide the top bar',
			options: [],
			callback: () => self.send('bar'),
		},

		ontop: {
			name: 'Window: keep on top',
			options: [onOffToggle('Keep on top')],
			callback: (event) => sendOnOff(self, 'ontop', event.options.mode),
		},

		fullscreen: {
			name: 'Window: full screen',
			options: [onOffToggle('Full screen')],
			callback: (event) => sendOnOff(self, 'fullscreen', event.options.mode),
		},

		settings: {
			name: 'Window: open / close settings',
			options: [],
			callback: () => self.send('settings'),
		},

		custom: {
			name: 'Custom OSC command',
			description: 'Sends any address, for example a preset with its own OSC address',
			options: [
				{ id: 'address', type: 'textinput', label: 'OSC address', default: '/prompter/toggle' },
				{
					id: 'value',
					type: 'textinput',
					label: 'Number to send (leave empty for none)',
					default: '',
				},
			],
			callback: (event) => {
				const address = String(event.options.address || '').trim()
				if (!address.startsWith('/')) {
					self.log('warn', 'An OSC address must start with /')
					return
				}
				self.send(address, String(event.options.value ?? '').trim())
			},
		},
	})
}
