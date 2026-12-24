//! MIDI assignments and learn

use super::*;

impl AppState {
    pub fn midi_settings(&self) -> MidiSettings {
        *self.midi.locked()
    }

    /// Channel listened to: 1–16, or `midi::OMNI`
    pub fn set_midi_channel(&self, channel: u8) {
        self.midi.locked().channel = channel.min(16);
        self.mark_dirty();
    }

    pub fn set_midi_clock(&self, on: bool) {
        self.midi.locked().clock = on;
        self.mark_dirty();
    }

    /// Whether the MIDI controller sends a release (CC49–56 at 0–63)
    pub fn set_midi_switch_release(&self, on: bool) {
        self.midi.locked().switch_release = on;
        self.mark_dirty();
    }

    /// The CC of the expression pedal (None: no pedal). Moves the pedal
    /// controls of the chain that followed the previous one, and assigns
    /// it to the ones following nothing.
    pub fn set_midi_expression(&self, controller: Option<u8>) -> Result<()> {
        if let Some(cc) = controller {
            if cc > 127 || crate::midi::is_global(cc) {
                return Err(anyhow!("CC {} is a global command", cc));
            }
        }
        let previous = std::mem::replace(&mut self.midi.locked().expression, controller);
        if let Some(cc) = controller {
            let pedal = self.pedal_parameters();
            let mut chain = self.effect_chain.locked();
            if let Some(previous) = previous.filter(|&p| p != cc) {
                chain.move_expression(previous, cc, &pedal);
            }
            chain.assign_expression(cc, None, &pedal);
        }
        self.mark_dirty();
        Ok(())
    }

    /// Position of the pedal control of a plugin, by URI (see
    /// `PluginInfo::pedal_parameter`)
    fn pedal_parameters(&self) -> impl Fn(&str) -> Option<usize> {
        let scanner = self.lv2_host.scanner();
        move |uri| scanner.find_by_uri(uri)?.pedal_parameter()
    }

    /// The pedal control of block `instance_id` of `chain`, if its plugin
    /// has one
    pub fn pedal_target(&self, chain: &EffectChainState, instance_id: usize) -> Option<MidiTarget> {
        let Some(ChainNode::Plugin { uri, .. }) = chain.find(instance_id) else {
            return None;
        };
        self.pedal_parameters()(uri).map(MidiTarget::Parameter)
    }

    /// Assign the expression pedal, when one is set, to the pedal controls
    /// of `chain` following no controller; `only`: just that block
    pub(super) fn assign_expression(&self, chain: &mut EffectChainState, only: Option<usize>) {
        let Some(cc) = self.midi_settings().expression else {
            return;
        };
        let assigned = chain.assign_expression(cc, only, self.pedal_parameters());
        if !assigned.is_empty() {
            debug!(cc, blocks = ?assigned, "Expression pedal assigned");
        }
    }

    /// Let a block switch itself on when its pedal moves and off once it
    /// rests heel down, or not
    pub fn set_auto_engage(&self, instance_id: usize, on: bool) -> Result<()> {
        let changed = {
            let mut chain = self.effect_chain.locked();
            if self.pedal_target(&chain, instance_id).is_none() {
                return Err(anyhow!("Block {} has no pedal", instance_id));
            }
            chain.update_pedal(instance_id, |p| p.auto_engage = on)
        };
        if !on {
            self.auto_engages.locked().forget(instance_id);
        }
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }

    /// Make a block target follow `controller`
    pub fn learn_midi(&self, controller: u8, instance_id: usize, target: MidiTarget) -> Result<()> {
        let mut chain = self.effect_chain.locked();
        chain.learn_midi(controller, instance_id, target)?;
        // A control follows one controller
        let symbol = self.switch_symbol(&chain, instance_id, target);
        chain.clear_switch(instance_id, symbol);
        if self.pedal_target(&chain, instance_id) == Some(target) {
            chain.update_pedal(instance_id, |p| p.unassigned = false);
        }
        drop(chain);
        self.mark_dirty();
        Ok(())
    }

    /// Port symbol of a target played by a footswitch: `Some(None)` is the
    /// block's on / off (or A/B), `None` a parameter that is no switch
    fn switch_symbol(
        &self,
        chain: &EffectChainState,
        instance_id: usize,
        target: MidiTarget,
    ) -> Option<Option<String>> {
        let MidiTarget::Parameter(index) = target else {
            return Some(None);
        };
        let Some(ChainNode::Plugin { uri, .. }) = chain.find(instance_id) else {
            return None;
        };
        let scanner = self.lv2_host.scanner();
        let info = scanner.find_by_uri(uri)?;
        let port = info.control_inputs().nth(index).filter(|p| p.toggled)?;
        Some(Some(port.symbol.clone()))
    }

    /// Make stomp switch `slot` play a target of a block, in place of the
    /// controller or the switch that did
    pub fn learn_switch(
        &self,
        slot: usize,
        instance_id: usize,
        target: MidiTarget,
        momentary: bool,
    ) -> Result<()> {
        let symbol = self
            .switch_symbol(&self.effect_chain.locked(), instance_id, target)
            .ok_or_else(|| anyhow!("A footswitch only plays switches: use a pedal or a knob"))?;
        // Checked before what the target followed is forgotten
        self.assign_stomp(slot, Some(instance_id), symbol.as_deref())?;
        self.clear_midi(instance_id, target);
        self.assign_stomp(slot, Some(instance_id), symbol.as_deref())?;
        self.set_stomp_momentary(slot, momentary)
    }

    /// The stomp switch assigned to a target of a block, and whether it is
    /// momentary
    pub fn learned_switch(&self, instance_id: usize, target: MidiTarget) -> Option<(usize, bool)> {
        let chain = self.effect_chain.locked();
        let symbol = self.switch_symbol(&chain, instance_id, target)?;
        let slot = chain.switch_of(instance_id, symbol.as_deref())?;
        Some((slot, chain.stomps.get(slot)?.mode.momentary))
    }

    /// Assignment of a target of a block, if any
    pub fn midi_assign(&self, instance_id: usize, target: MidiTarget) -> Option<MidiAssign> {
        self.effect_chain.locked().midi_assign(instance_id, target)
    }

    /// Heel and toe (percent of the range) of a learned target
    pub fn set_midi_range(&self, instance_id: usize, target: MidiTarget, heel: u8, toe: u8) {
        if self
            .effect_chain
            .locked()
            .set_midi_range(instance_id, target, heel, toe)
        {
            self.mark_dirty();
        }
    }

    /// Forget the controller, or the footswitch, of a target. Cleared on a block's pedal, the
    /// expression pedal is no longer assigned to it.
    pub fn clear_midi(&self, instance_id: usize, target: MidiTarget) {
        let mut chain = self.effect_chain.locked();
        let mut changed = chain.clear_midi(instance_id, target);
        let symbol = self.switch_symbol(&chain, instance_id, target);
        changed |= chain.clear_switch(instance_id, symbol);
        if self.pedal_target(&chain, instance_id) == Some(target) {
            changed |= chain.update_pedal(instance_id, |p| p.unassigned = true);
        }
        drop(chain);
        if changed {
            self.mark_dirty();
        }
    }

    /// Apply a learned CC to the targets following it; returns the targets
    /// that changed
    pub fn midi_controller(&self, controller: u8, value: u8) -> Vec<(usize, MidiTarget)> {
        let (targets, engaging) = {
            let chain = self.effect_chain.locked();
            let targets = chain.midi_targets(controller);
            // Blocks with auto on / off whose pedal follows this controller
            let engaging: Vec<usize> = targets
                .iter()
                .filter(|a| {
                    chain.pedal(a.instance_id).auto_engage
                        && self.pedal_target(&chain, a.instance_id) == Some(a.target)
                })
                .map(|a| a.instance_id)
                .collect();
            (targets, engaging)
        };
        let mut changed = Vec::new();
        let now = std::time::Instant::now();
        for instance_id in engaging {
            let engage = self.auto_engages.locked().moved(instance_id, value, now);
            if let Some(on) = engage {
                self.auto_switch(instance_id, on, &mut changed);
            }
        }
        for assign in targets {
            let (instance_id, target) = (assign.instance_id, assign.target);
            let position = assign.position(value);
            let done = match target {
                MidiTarget::Bypass => self.set_block_enabled(instance_id, position >= 0.5),
                MidiTarget::Parameter(index) => self.midi_parameter(instance_id, index, position),
            };
            match done {
                Ok(true) => changed.push((instance_id, target)),
                Ok(false) => {}
                Err(e) => warn!(
                    controller,
                    error = format_args!("{e:#}"),
                    "MIDI CC not applied"
                ),
            }
        }
        changed
    }

    /// Switch off the blocks with auto on / off whose pedal has rested heel
    /// down long enough (polled a few times a second); returns them
    pub fn pedals_rested(&self, now: std::time::Instant) -> Vec<(usize, MidiTarget)> {
        let rested = self.auto_engages.locked().rested(now);
        let mut changed = Vec::new();
        for instance_id in rested {
            // Turned off meanwhile: left alone
            if self.effect_chain.locked().pedal(instance_id).auto_engage {
                self.auto_switch(instance_id, false, &mut changed);
            }
        }
        changed
    }

    fn auto_switch(&self, instance_id: usize, on: bool, changed: &mut Vec<(usize, MidiTarget)>) {
        match self.set_block_enabled(instance_id, on) {
            Ok(true) => changed.push((instance_id, MidiTarget::Bypass)),
            Ok(false) => {}
            Err(e) => warn!(
                instance_id,
                error = format_args!("{e:#}"),
                "Auto on / off not applied"
            ),
        }
    }

    /// Turn a block on or off (an A/B split: to A or B); returns whether it
    /// changed
    pub fn set_block_enabled(&self, instance_id: usize, enabled: bool) -> Result<bool> {
        let current = self
            .effect_chain
            .locked()
            .switched_on(instance_id)
            .ok_or_else(|| anyhow!("Node {} not found", instance_id))?;
        if current == enabled {
            return Ok(false);
        }
        if self
            .effect_chain
            .locked()
            .ab_selected(instance_id)
            .is_some()
        {
            self.toggle_split_ab(instance_id)?;
        } else {
            self.toggle_bypass(instance_id)?;
        }
        Ok(true)
    }

    /// Set parameter `index` of a block from a CC value, over the range of
    /// the port; returns whether it changed
    /// Set a parameter to `position` (0–1) of its range; returns whether it
    /// changed
    fn midi_parameter(&self, instance_id: usize, index: usize, position: f32) -> Result<bool> {
        let (uri, current) = {
            let chain = self.effect_chain.locked();
            let uri = match chain.find(instance_id) {
                Some(ChainNode::Plugin { uri, .. }) => uri.clone(),
                _ => return Err(anyhow!("Plugin {} not found", instance_id)),
            };
            let current = chain
                .params
                .get(&instance_id)
                .and_then(|p| p.get(index))
                .copied();
            (uri, current)
        };
        let port = self
            .lv2_host
            .scanner()
            .find_by_uri(&uri)
            .and_then(|info| info.control_inputs().nth(index).cloned())
            .ok_or_else(|| anyhow!("Parameter {} not found", index))?;
        let target = if port.toggled {
            if position >= 0.5 {
                port.max
            } else {
                port.min
            }
        } else if port.enumeration && !port.scale_points.is_empty() {
            let mut values: Vec<f32> = port.scale_points.iter().map(|(_, v)| *v).collect();
            values.sort_by(f32::total_cmp);
            let last = values.len() - 1;
            values[((position.clamp(0.0, 1.0) * last as f32).round() as usize).min(last)]
        } else {
            crate::midi::scale(
                position,
                port.min,
                port.max,
                port.integer || port.enumeration,
            )
        };
        if current == Some(target) {
            return Ok(false);
        }
        self.set_parameter(instance_id, index, target)?;
        Ok(true)
    }
}
