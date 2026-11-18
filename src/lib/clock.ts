// Turns the computer's time into text for the top bar, such as "14:05" or
// "2:05:09 PM". Done by hand so it looks the same on every computer.

export function formatClock(date: Date, use24Hour: boolean, showSeconds: boolean): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  const hours = date.getHours();
  const minutes = pad(date.getMinutes());
  const seconds = showSeconds ? ":" + pad(date.getSeconds()) : "";

  if (use24Hour) {
    return pad(hours) + ":" + minutes + seconds;
  }
  const twelve = hours % 12 === 0 ? 12 : hours % 12;
  return twelve + ":" + minutes + seconds + (hours < 12 ? " AM" : " PM");
}
