<script lang="ts">
	import { onMount } from "svelte";
	import { listen } from "@tauri-apps/api/event";

	let status = "Waiting for PowerPoint...";
	let slide = 0;
	let total = 0;
	let mode = "";
	let notes = "";

	onMount(() => {
	const stop = listen<string>("bridge-event", (event) => {
      const data = JSON.parse(event.payload);
      if (data.type === "slide") {
        slide = data.slide;
        total = data.total;
        mode = data.mode;
        notes = data.notes;
        status = "";
      } else if (data.type === "status") {
        status =
          data.state === "no_powerpoint"
            ? "PowerPoint isn't running"
            : "No presentation open";
      }
    });
    return () => {
      stop.then((unlisten) => unlisten());
    };
  });
</script>

<main>
	{#if status}
	<p class="status">{status}</p>
	{:else}
	<p class="status">Slide {slide} of {total} ({mode})</p>
	<div class="notes">{notes}</div>
	{/if}
</main>

<style>
	:global(body) {
	margin: 0;
	background: #111;
	color: #fff;
	font-family: sans-serif;
	}
	main {
	padding: 1.5rem;
	}
	.status {
	opacity: 0.6;
	font-size: 1rem;
	}
	.notes {
	font-size: 2rem;
	line-height: 1.5;
	white-space: pre-wrap;
	}
</style>