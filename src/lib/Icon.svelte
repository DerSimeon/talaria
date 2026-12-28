<script lang="ts" module>
  const paths = {
  archive: 'M3 5h18v4H3zM5 9v10h14V9M10 13h4', trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5',
  star: 'M12 3.5l2.6 5.5 6 .8-4.400 4.100 1.100 6L12 17l-5.300 2.900 1.100-6-4.400-4.100 6-.8z',
  reply: 'M9 6L4 11l5 5M4 11h10a6 6 0 016 6v2', forward: 'M15 6l5 5-5 5M20 11H10a6 6 0 00-6 6v2',
  all: 'M7 6l-5 5 5 5M12 6l-5 5 5 5M7 11h8a6 6 0 016 6v2', pen: 'M4 20l1-4L16 5l3 3L8 19zM14 7l3 3',
  search: 'M11 4a7 7 0 100 14 7 7 0 000-14zM16 16l5 5', clip: 'M20 11l-8 8a5 5 0 01-7-7l8.500-8.500a3.300 3.300 0 014.700 4.700L10 16.500a1.600 1.600 0 01-2.300-2.300L15 7',
  mail: 'M3 6h18v12H3zM3 7l9 7 9-7', check: 'M5 12l5 5 9-10', save: 'M12 4v11M7 11l5 5 5-5M5 20h14', list: 'M9 6h11M9 12h11M9 18h11M4.500 6h.01M4.500 12h.01M4.500 18h.01', numbers: 'M10 6h10M10 12h10M10 18h10M4 4.500l1.500-1v5M4 14.500c0-1.500 2.500-1.500 2.500 0 0 1-2.500 2-2.500 3h2.500', quote: 'M5 5v14M10 8h10M10 12h10M10 16h6', link: 'M10 14a4 4 0 005.700 0l3-3a4 4 0 00-5.700-5.700l-1 1M14 10a4 4 0 00-5.700 0l-3 3a4 4 0 005.700 5.700l1-1', clear: 'M6 5h12M12 5l-2 9M4 4l16 16M8 19h7', close: 'M6 6l12 12M18 6L6 18', back: 'M14 5l-7 7 7 7',
  gear: 'M4 7h10M18 7h2M4 17h2M10 17h10M16 5v4M8 15v4', image: 'M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15 9h.01', undo: 'M8 5L4 9l4 4M4 9h10a5 5 0 010 10H9',
  file: 'M6 3h8l4 4v14H6zM14 3v4h4', inbox: 'M4 13l3-8h10l3 8v6H4zM4 13h5l1 2h4l1-2h5', sent: 'M4 12L20 4l-5 16-3-7zM12 13l8-9', down: 'M7 10l5 5 5-5', up: 'M7 14l5-5 5 5', plus: 'M12 5v14M5 12h14', keys: 'M3 7h18v10H3zM7 11h.01M11 11h.01M15 11h.01M8 14h8', refresh: 'M19 12a7 7 0 11-2-5l2 2M19 4v5h-5', user: 'M12 4a4 4 0 100 8 4 4 0 000-8zM4 20a8 8 0 0116 0', junk: 'M12 3l9 16H3zM12 9v5M12 16.500h.01', folder: 'M3 6h6l2 2h10v11H3z' };
  export type IconName = keyof typeof paths;
</script>

<script lang="ts">
  let { name }: { name: IconName } = $props();
</script>

<svg class="i" viewBox="0 0 24 24" aria-hidden="true"><path d={paths[name]} /></svg>
