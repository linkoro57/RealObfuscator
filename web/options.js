// The controls mirror the public Rust configuration. Validation belongs to Rust.
const toggle = (key, label, help = '') => ({ key, label, help, type: 'checkbox' });
const number = (key, label, min, max, help = '') => ({ key, label, min, max, help, type: 'number' });
const select = (key, label, values, help = '') => ({ key, label, values, help, type: 'select' });
export const groups = [
  { title: 'Transformations', fields: [
    toggle('optimize_code', 'Optimize code', 'Simplifies literal expressions and removes unreachable branches before obfuscation. Keeps calls and evaluation order; performance gains depend on the script.'),
    toggle('rename_identifiers', 'Rename local bindings'),
    toggle('encrypt_strings', 'Encode strings'),
    toggle('split_strings', 'Split long strings', 'Applied to strings of at least 32 bytes when string encoding is enabled.'),
    toggle('obfuscate_numbers', 'Transform integers'),
    toggle('table_indirection', 'Hide property access'),
    toggle('control_flow_flatten', 'Flatten native control flow', 'Applies to eligible statement regions, including native VM fallbacks.'),
    toggle('inject_dead_code', 'Add decoy blocks'),
    toggle('anti_tamper', 'Check data integrity', 'Detects some changes to encoded data. The checks can still be modified.'),
  ] },
  { title: 'Virtual machine', fields: [
    toggle('virtualize', 'Enable virtualization'),
    toggle('virtualize_chunk', 'Virtualize the main chunk'),
    select('vm_hardening', 'VM diversification', [['basic', 'Basic'], ['client-max', 'Client max'], ['max', 'Max']]),
    toggle('vm_scatter_data', 'Scatter VM tables', 'Increases output size and load cost.'),
    toggle('vm_bind_strings', 'Bind strings to prototypes'),
    toggle('vm_native_string_fallback', 'Bind strings in native fallbacks', 'Protects literals while retaining native function bodies and stack/environment behavior. Requires prototype-bound strings.'),
    toggle('vm_literal_programs', 'Reconstruct strings through VM instructions', 'Uses shuffled recipes with state-dependent scratch memory. Requires bound strings and integrity checks; increases size and runtime cost. This does not guarantee secrecy.'),
    toggle('vm_pack_bytecode', 'Pack bytecode'),
    toggle('vm_pack_constants', 'Pack constants'),
    toggle('vm_predecode_bytecode', 'Cache decoded instructions', 'Faster execution with a retained plaintext instruction cache.'),
    toggle('require_function_vm', 'Reject native function fallbacks'),
    toggle('require_chunk_vm', 'Require main-chunk virtualization'),
    toggle('require_bound_strings', 'Require all strings to be bound', 'Requires integrity checks, prototype-bound strings and either main-chunk virtualization or native string binding.'),
  ] },
  { title: 'Strings and identifiers', fields: [
    select('string_decode_mode', 'String decoding', [['lazy', 'On demand'], ['eager', 'At startup']]),
    toggle('cache_strings', 'Cache decoded strings', 'Speeds up repeated access by keeping plaintext values.'),
    number('name_min_length', 'Minimum name length', 1, 128),
    number('name_max_length', 'Maximum name length', 1, 128),
  ] },
  { title: 'Control flow and numbers', fields: [
    number('min_blocks_for_cff', 'Flattening threshold', 2, 128),
    select('dead_code_density', 'Decoy density', [['low', 'Low'], ['medium', 'Medium'], ['high', 'High']]),
    number('fake_function_count', 'Decoy function count', 0, 64),
    number('mba_depth', 'Numeric expression depth', 1, 3),
    toggle('skip_trivial_numbers', 'Keep the numbers 0 and 1'),
    toggle('opaque_predicates', 'Add arithmetic predicates', 'Legacy option: easily simplified noise, disabled by presets.'),
  ] },
  { title: 'Output', fields: [
    toggle('strip_types', 'Strip type annotations'),
    toggle('strip_comments', 'Strip comments'),
    toggle('wrap_in_iife', 'Wrap in a function', 'Isolates source locals from helpers. Adds a call frame and requires type stripping.'),
    { key: 'build_id', label: 'Build identifier', type: 'text', help: 'Empty: automatic identifier. Visible in the output header.' },
  ] },
];
export const fields = groups.flatMap(group => group.fields);
export const descriptions = {
  light: 'Local renaming and string encoding with low overhead.',
  endorser: 'On-demand string decoding, string fragmentation and integer transformations.',
  advanced: 'Native Luau with property indirection and control-flow dispatch.',
  maximum: 'Virtualizes supported code and keeps native fallbacks. Reports where coverage is reduced.',
};
export function defaults(preset) {
  const enhanced = preset !== 'light';
  const advanced = preset === 'advanced';
  const vm = preset === 'maximum';
  return {
    optimize_code: false, rename_identifiers: true, encrypt_strings: true, split_strings: enhanced,
    cache_strings: !vm, obfuscate_numbers: enhanced, control_flow_flatten: advanced,
    opaque_predicates: false, inject_dead_code: advanced || vm, table_indirection: advanced || vm,
    anti_tamper: enhanced, virtualize: vm, virtualize_chunk: true, vm_scatter_data: vm,
    vm_bind_strings: vm, vm_literal_programs: false, vm_native_string_fallback: vm,
    require_bound_strings: false, require_function_vm: false, require_chunk_vm: false,
    name_min_length: 8, name_max_length: 14,
    string_decode_mode: enhanced ? 'lazy' : 'eager', mba_depth: 2, skip_trivial_numbers: true,
    min_blocks_for_cff: 3, dead_code_density: 'medium', fake_function_count: 5,
    wrap_in_iife: false, vm_hardening: vm ? 'max' : 'basic', vm_pack_bytecode: vm,
    vm_pack_constants: vm, vm_predecode_bytecode: vm, strip_comments: true,
    strip_types: false, build_id: '',
  };
}
export function renderOptions(container) {
  for (const group of groups) {
    const fieldset = document.createElement('fieldset'); fieldset.className = 'option-group';
    const legend = document.createElement('legend'); legend.textContent = group.title; fieldset.append(legend);
    for (const field of group.fields) {
      const row = document.createElement('div'); row.className = 'option';
      const label = document.createElement('label'); label.htmlFor = `option-${field.key}`; label.textContent = field.label;
      const input = document.createElement(field.type === 'select' ? 'select' : 'input');
      input.id = label.htmlFor; input.dataset.option = field.key;
      if (field.type === 'select') for (const [value, text] of field.values) input.add(new Option(text, value));
      else input.type = field.type;
      if (field.type === 'number') { input.min = field.min; input.max = field.max; input.step = '1'; input.required = true; }
      if (field.help) { const help = document.createElement('small'); help.id = `${input.id}-help`; help.textContent = field.help; label.append(help); input.setAttribute('aria-describedby', help.id); }
      row.append(label, input); fieldset.append(row);
    }
    container.append(fieldset);
  }
}
export function setOptions(preset) {
  const values = defaults(preset);
  for (const field of fields) {
    const input = document.getElementById(`option-${field.key}`);
    if (field.type === 'checkbox') input.checked = values[field.key]; else input.value = values[field.key];
  }
  syncDependencies(false);
}
export function syncDependencies(clear = true) {
  const vm = document.getElementById('option-virtualize').checked;
  const vmFields = groups[1].fields.filter(field => field.key !== 'virtualize');
  for (const field of vmFields) {
    const input = document.getElementById(`option-${field.key}`);
    input.disabled = !vm;
    input.closest('.option').classList.toggle('disabled', !vm);
    if (!vm && clear && field.type === 'checkbox') input.checked = false;
  }
}
export function settings(preset, seed, pretty) {
  const result = { preset, seed, minify: !pretty };
  for (const field of fields) {
    const input = document.getElementById(`option-${field.key}`);
    if (!input.reportValidity()) throw new Error(`Invalid setting : ${field.label}`);
    const value = field.type === 'checkbox' ? input.checked : field.type === 'number' ? input.valueAsNumber : input.value;
    if (field.key !== 'build_id' || value.trim()) result[field.key] = value;
  }
  return result;
}
