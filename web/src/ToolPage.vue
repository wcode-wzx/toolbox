<script setup lang="ts">
import './tool-controls.css'
defineProps<{title:string}>()
</script>
<template>
  <div class="pg plugin-workspace">
    <main class="pg-scroll plugin-scroll">
      <div class="pg-page plugin-page">
        <header>
          <h1 class="pg-inline"><span class="app-icon"><slot name="icon"/></span>{{title}}</h1>
          <div class="tools"><slot name="actions"/></div>
        </header>
        <slot/>
      </div>
    </main>
  </div>
</template>
