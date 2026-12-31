<script lang="ts">
  import ThemePickerPanel from "@/components/ThemePickerPanel.svelte";
  import {
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
  } from "@/components/ui";
</script>

<!-- Full card for Account settings. -->
<Card>
  <CardHeader class="space-y-1.5 pb-4">
    <CardTitle>Appearance</CardTitle>
    <CardDescription>
      Presets, corner radius, page density, and full color control. Saved in
      this browser and, when logged in, on your account.
    </CardDescription>
  </CardHeader>
  <CardContent class="pt-0">
    <ThemePickerPanel />
  </CardContent>
</Card>
