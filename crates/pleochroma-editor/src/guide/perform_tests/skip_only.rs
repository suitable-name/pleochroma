//! The action steps no recipe can perform: a drag, a click on the stone, a dialog, or an event
//! the recipe table does not turn into a command.
//!
//! [`SKIP_ONLY`] lists each one as its guide id and step title, sorted by guide id and then
//! title. The walk supplies the imported design by hand and stops at any other listed step.
//! A missing recipe outside this list fails the walk, and the list test checks both directions.

/// Every action step of the static guides that has no recipe, as (guide id, step title).
pub(super) const SKIP_ONLY: &[(&str, &str)] = &[
    // The command palette reports that it opened; no recipe opens it.
    ("app-command-palette", "Run a command"),
    // The glossary dialog reports that it opened.
    ("app-glossary", "Open the glossary"),
    // The library reports a shape or gear choice; the list resets through the Filters panel.
    ("library-filters", "Pick a shape"),
    // The library's narrow filters are cleared in the panel; only the UI says so.
    ("library-filters", "Put everything back"),
    // The library reports a released range handle.
    ("library-filters", "Range filters"),
    // Sorting happens in the drop-down; the library reports the change.
    ("library-filters", "Sort the list"),
    // The Import panel reads a file the learner picked.
    ("library-import", "Import it"),
    // The learner exports a file through the Save dialog first.
    ("library-import", "Make a file to import"),
    // The learner clicks a card; the editor reports the design replaced.
    ("library-load-design", "Open a design"),
    // Choosing a rough shape in the planner is a click on a tile.
    ("library-planner-model-rough", "Choose a Shape"),
    // A click on a face or edge of the rough in the 3D view.
    ("library-planner-model-rough", "Cut in the Picture"),
    // Orbiting the planner's picture is a drag.
    ("library-planner-model-rough", "Look from Every Side"),
    // The Rough Planner window opens from the menu bar.
    ("library-planner-model-rough", "Open the Planner"),
    // The planner's own undo button takes a model edit back.
    ("library-planner-model-rough", "Take the Cut Back"),
    // Open in Editor replaces the design in the editor with the planned stone.
    (
        "library-planner-open-in-editor",
        "Open a Stone in the Editor",
    ),
    // Making a plan in the planner needs its window and its own Plan button.
    ("library-planner-open-in-editor", "Plan a Layout"),
    // The planner reports which result card is picked.
    ("library-planner-results", "Find the Designs in the Library"),
    // The planner unfolds a Cut Plan under a result card.
    ("library-planner-results", "Open the Cut Plan"),
    // The planner reports which design row is picked.
    ("library-planner-results", "Pick a Design"),
    // The planner reports which result card is picked.
    ("library-planner-results", "Pick a Layout"),
    // Making a plan in the planner needs its window and its own Plan button.
    ("library-planner-results", "Plan a Layout"),
    // A saved plan is opened from the Saved Plans tab in the planner.
    ("library-planner-saved-plans", "Open It Again"),
    // Making a plan in the planner needs its window and its own Plan button.
    ("library-planner-saved-plans", "Plan a Layout"),
    // The planner exports a saved plan to a file through a Save dialog.
    ("library-planner-saved-plans", "Share a Plan as a File"),
    // Starring results and saving them in the planner is a click on its cards.
    ("library-planner-saved-plans", "Star and Save"),
    // The Rough Planner window opens from the menu bar.
    ("library-rough-planner", "Open the Rough Planner"),
    // Making a plan in the planner needs its window and its own Plan button.
    ("library-rough-planner", "Plan"),
    // Clicking the cross in the search box empties it.
    ("library-search", "Clear it"),
    // The learner clicks a card in the library list.
    ("library-search", "Select a design"),
    // Typing in the search box is typing, not an edit of the design.
    ("library-search", "Type in the search box"),
    // The Material Editor is no part of the guide's own controls; a saved material is reported as an event.
    (
        "materials-axis-curves",
        "Give the extraordinary ray a curve",
    ),
    // A click on a color preset in the Stone tab.
    ("materials-best-blue-tanzanite", "Choose Best Blue Face-Up"),
    // A click on a color preset in the Stone tab.
    ("materials-best-blue-tanzanite", "Choose Violet Face-Up"),
    // Dragging the Second Axis slider in the Stone tab.
    ("materials-best-blue-tanzanite", "Set the Second Axis"),
    // A click on a built-in color variant tile.
    ("materials-color-variants", "Pick a built-in variant"),
    // Saving a color variant is a name row and a Save button in the Color section.
    ("materials-color-variants", "Save it as a variant"),
    // The per-direction color editor is a panel of sliders and an Apply Color button.
    ("materials-color-variants", "Set the Along color yourself"),
    // Dragging the Coverage slider in the Stone tab.
    ("materials-labradorite-schiller", "Change the coverage"),
    // A click on the Pinfire pattern in the Stone tab.
    ("materials-opal-play-of-color", "Choose Pinfire"),
    // The Seed field and Reseed button redraw the patches in the Stone tab.
    ("materials-opal-play-of-color", "Draw the patches again"),
    // Dragging the Color Range slider in the Stone tab.
    ("materials-opal-play-of-color", "Move the color range"),
    // A click on the Through the Table preset in the Stone tab.
    ("materials-orient-sapphire", "Look through the table"),
    // Set for This Stone is a button in the Stone tab.
    ("materials-orient-sapphire", "Set the axis for this stone"),
    // The Crystal Axis button lies over the picture; the view aid reports it.
    ("materials-orient-sapphire", "Show the Crystal Axis"),
    // Dragging the Inclusion Haze slider in the Stone tab.
    ("materials-polish-quality", "Add haze inside"),
    // A choice in the Surface Finish list of the inspector.
    ("materials-polish-quality", "Back to a perfect polish"),
    // A choice in the Surface Finish list of the inspector.
    ("materials-polish-quality", "Make it rougher"),
    // A choice in the Surface Finish list of the inspector.
    ("materials-polish-quality", "Polish the crown"),
    // Ticking Custom Angle and dragging its slider under Surface Finish.
    ("materials-scratch-direction", "Fix one direction"),
    // A choice in the Surface Finish list of the inspector.
    ("materials-scratch-direction", "Polish the pavilion"),
    // The As Material button in the Stone tab.
    ("materials-set-crystal-axis", "Back to the material's axis"),
    // Dragging the c-axis handle over the stone.
    ("materials-set-crystal-axis", "Drag the handle"),
    // Escape during a drag of the c-axis handle.
    ("materials-set-crystal-axis", "Escape puts it back"),
    // The Crystal Axis button lies over the picture; the view aid reports it.
    ("materials-set-crystal-axis", "Show the Crystal Axis"),
    // A click on the Cat's-Eye Silk preset in the Stone tab.
    ("materials-silk-sapphire", "A Cat's-Eye needs a Second Axis"),
    // A click on the Star Silk preset in the Stone tab.
    ("materials-silk-sapphire", "Choose a silk preset"),
    // Set for This Stone is a button in the Stone tab.
    ("materials-silk-sapphire", "Set the axis for this stone"),
    // Dragging the Silk Turn slider in the Stone tab.
    ("materials-silk-sapphire", "Turn the silk"),
    // A click on the In the Table Plane preset in the Stone tab.
    (
        "materials-tourmaline-axis-in-table",
        "Lay the axis in the table plane",
    ),
    // Moving the Azimuth slider in the Stone tab.
    (
        "materials-tourmaline-axis-in-table",
        "Set Azimuth to 90 degrees",
    ),
    // A click on the Along the Width preset in the Stone tab.
    (
        "materials-tourmaline-axis-in-table",
        "Turn it along the width",
    ),
    // The Color Pattern window opens from the Stone tab.
    (
        "materials-zone-colors-from-variants",
        "Open the Color Pattern window",
    ),
    // A tile in the Start From... gallery of the Color Pattern window.
    (
        "materials-zone-colors-from-variants",
        "Start from the Watermelon template",
    ),
    // The From variant lists and the Done button of the Color Pattern window.
    (
        "materials-zone-colors-from-variants",
        "Take the zone colors from variants",
    ),
    // The learner chooses the girdle width for their own stone.
    (
        "new-design-walkthrough",
        "Yield and carat weight (optional)",
    ),
    // Deep Solve needs figures printed for the design; only the interface knows whether it can run.
    ("optimizing-deep-solve", "Make Deep Solve usable"),
    // The Deep Solve button starts a background run.
    ("optimizing-deep-solve", "Run Deep Solve"),
    // The learner waits for the Deep Solve run to finish.
    ("optimizing-deep-solve", "Wait for the verdict"),
    // Applying a path to the design, or leaving it, is a click on a card.
    ("optimizing-explore-paths", "Apply it, or leave it"),
    // The Explore Paths button starts a background run.
    (
        "optimizing-explore-paths",
        "Let the app look for other ways forward",
    ),
    // The Look at This Design button senses the stone.
    ("optimizing-explore-paths", "Let the app say what it sees"),
    // A Preview click on a path card shows it on the stone.
    ("optimizing-explore-paths", "Look at a path on the stone"),
    // The Apply This Candidate button uses the search result on the design.
    ("optimizing-optimize", "Apply a candidate"),
    // An AIM FOR tile and the weight boxes under Custom are a click in the Optimize tab.
    ("optimizing-optimize", "Choose what to favor"),
    // The angle ranges dialog of the Optimize tab.
    ("optimizing-optimize", "Look at what may change"),
    // Picking a search candidate is a click on a result row.
    ("optimizing-optimize", "Read and pick a candidate"),
    // The Optimize button starts a background search.
    ("optimizing-optimize", "Run a short search"),
    // The Retarget dialog searches for better angles before Apply.
    ("optimizing-retarget-optimize", "Search and apply"),
    // The Retarget dialog applies its proposal through the dialog's own Apply button.
    ("optimizing-retarget-shift", "Retarget to quartz"),
    // The Angle Sweep dialog runs and uses a row of the table.
    ("optimizing-sweep", "Run a sweep and use an angle"),
    // The Two Tiers heat map is a drag and a click in the sweep dialog.
    (
        "optimizing-sweep-two-tiers",
        "Run a two-tier sweep and use a pair",
    ),
    // The Accept button in Tune keeps a trial.
    ("optimizing-tune-by-hand", "Accept the crown"),
    // The Accept button in Tune keeps a trial.
    ("optimizing-tune-by-hand", "Accept the pavilion"),
    // A click on Next Tier and on a nudge button in Tune.
    ("optimizing-tune-by-hand", "Go on to the crown"),
    // A click on a tier row and on a nudge button in Tune.
    ("optimizing-tune-by-hand", "Nudge the pavilion"),
    // Cutting Mode covers the window; marking a step is its own event.
    ("output-cutting-mode", "Open it and mark a step"),
    // The sheet is written through the export's Save dialog.
    ("output-cutting-sheet", "Export it"),
    // The diagram PNG is written through the export's Save dialog.
    ("output-diagram-png", "Export it"),
    // The .asc file is written through the export's Save dialog.
    ("output-export-asc", "Export it"),
    // The .gcs file is written through the export's Save dialog.
    ("output-export-gcs", "Export it"),
    // Open replaces the design with a file picked in the Open dialog.
    ("output-open", "Open it"),
    // The learner saves a file first with the Save dialog.
    ("output-open", "Save the design first"),
    // The export dialog opens from the picture's Export menu.
    ("output-render-jobs", "Add it to the queue"),
    // The Render Jobs window opens from the Jobs button or the menu bar.
    ("output-render-jobs", "Open the Render Jobs window"),
    // The export dialog opens from the picture's Export menu.
    ("output-render-jobs", "Open the export dialog"),
    // Export Script asks for a folder in a dialog.
    ("output-render-jobs-queue", "Export a script"),
    // The Render Jobs window opens from the Jobs button or the menu bar.
    ("output-render-jobs-queue", "Open the Render Jobs window"),
    // Pause Queue is a button of the Render Jobs window.
    ("output-render-jobs-queue", "Pause the queue"),
    // Add to Queue saves a picture job in the export dialog.
    ("output-render-jobs-queue", "Queue a picture"),
    // Resume puts a paused job back in line.
    ("output-render-jobs-queue", "Resume the job"),
    // Start Queue starts the job list; the progress runs on its own.
    ("output-render-jobs-queue", "Start the queue"),
    // The design is written through the Save dialog.
    ("output-save", "Save the design"),
    // Find the Axis and the tilt fields of the planner's Crystal Axis card.
    ("planning-override-orientation", "Find the direction"),
    // The planner's Crystal Axis card has its own Known button.
    ("planning-override-orientation", "Give the rough an axis"),
    // Lock and Plan are buttons of the planner's stone rows.
    (
        "planning-override-orientation",
        "Lock the stone and plan again",
    ),
    // Open in Editor sends the planned stone to the editor.
    ("planning-override-orientation", "Open it in the editor"),
    // A pose and a Reason are typed and clicked in a planner stone row.
    ("planning-override-orientation", "Override one stone"),
    // The planner's Plan button starts a plan.
    ("planning-override-orientation", "Plan the rough"),
    // The High Contrast switch is in the Preferences dialog.
    ("prefs-high-contrast", "Switch it on"),
    // The Simple | Advanced pill switches the interface back.
    ("prefs-interface-mode", "Switch back"),
    // The Simple | Advanced pill switches the interface.
    ("prefs-interface-mode", "Switch the interface"),
    // The Interface Scale drop-down is in the Preferences dialog.
    ("prefs-interface-scale", "Choose a scale"),
    // Clicking a facet of the stone selects its tier.
    ("prefs-larger-handles", "Select a facet"),
    // The Larger Handles switch is in the Preferences dialog.
    ("prefs-larger-handles", "Switch it on"),
    // A choice in the Auto-Solve menu of the Solve button's chevron.
    ("solving-auto-solve", "Choose 300 ms"),
    // A choice in the Auto-Solve menu of the Solve button's chevron.
    ("solving-auto-solve", "Choose Off"),
    // Left-clicking the newest History row jumps forward in the list.
    ("solving-history", "Go forward again"),
    // Half-Width and Apply Preform are the Preform tab's own fields and button.
    ("solving-preform", "Make the rough wider"),
    // Edit as Text opens a dialog that is laid against the Baseline.
    ("solving-raw-text", "Edit the instructions as text"),
    // A click in the Baseline menu opens the Compare to Baseline table.
    ("solving-snapshot-compare", "Compare to the Baseline"),
    // Compare Visually opens a separate compare window.
    ("solving-snapshot-compare", "See both stones"),
    // A choice in the Auto-Solve menu of the Solve button's chevron.
    ("solving-solve", "Turn auto-solve off"),
    // Keep as Trial is a button in the VS BASELINE card.
    ("solving-trials", "Keep a second trial"),
    // Keep as Trial is a button in the VS BASELINE card.
    ("solving-trials", "Keep a trial"),
    // The Baseline is set from a trial's row; only the UI says so.
    ("solving-trials", "Make a trial the Baseline"),
    // Restore picks the trial row and clicks Restore under the table.
    ("solving-trials", "Restore the first trial"),
    // Clicking Compare Pictures opens the compare window or the text list.
    ("solving-variants", "Compare two designs"),
    // Variant rows have their own Open button in the Variants view.
    ("solving-variants", "Go back to the first variant"),
    // A name row and a Save button in the Variants view.
    ("solving-variants", "Save a second variant"),
    // A name row and a Save button in the Variants view.
    ("solving-variants", "Save the first variant"),
    // The verdict badge opens its list of reasons.
    ("solving-verdict", "Look again"),
    // The verdict badge opens its list of reasons.
    ("solving-verdict", "Open the reasons"),
    // The verdict's Add a Table Fix button repairs the missing table.
    ("solving-verdict-fixes", "Add a table with a Fix"),
    // The verdict's Snap to Teeth Fix button rounds the index.
    ("solving-verdict-fixes", "Snap it to the teeth"),
    // An index typed into the Tier tab's Indices box.
    ("solving-verdict-fixes", "Type an index between two teeth"),
    // The imported design is opened from a file or the library.
    ("tiers-adopt-imported-meets", "Open an imported design"),
    // The Color Pattern window's Pattern tiles are a click.
    ("viewing-color-pattern", "Add the Watermelon pattern"),
    // The Material Editor is no part of the guide's own controls; a saved material is reported as an event.
    ("viewing-color-pattern", "Make a material with a color"),
    // The Material Editor is no part of the guide's own controls; a saved material is reported as an event.
    ("viewing-custom-material", "Make a material"),
    // The slider is dragged to the end of the stone.
    ("viewing-cut-slider", "Back to the finished stone"),
    // The slider is dragged to the end of the stone.
    ("viewing-cut-slider", "Go back to the rough"),
    // The slider is dragged one step along.
    ("viewing-cut-slider", "Step through the cuts"),
    // A lighting rig is chosen in the gallery of the Lighting tab.
    ("viewing-design-lighting", "Choose the lighting"),
    // Lighting is forgotten through a button of the Lighting tab.
    ("viewing-design-lighting", "Forget it again"),
    // Lighting is kept through a button of the Lighting tab.
    ("viewing-design-lighting", "Save it for this design"),
    // A handle on the diagram is dragged.
    ("viewing-diagram", "Drag a handle on the diagram"),
    // A click on the Pavilion pill enlarges the panel.
    ("viewing-diagram", "Enlarge a panel"),
    // A click on a facet of the diagram picks it.
    ("viewing-diagram", "Pick a facet"),
    // Dragging the angle handle on the stone.
    ("viewing-drag-handles", "Drag the angle handle"),
    // Dragging the depth handle on the stone.
    ("viewing-drag-handles", "Drag the depth handle"),
    // Clicking a facet of the stone selects its tier.
    ("viewing-drag-handles", "Select a tier"),
    // Dragging the index handle on the stone.
    (
        "viewing-drag-handles",
        "Turn the tier with the index handle",
    ),
    // A lighting rig is chosen in the gallery of the Lighting tab.
    ("viewing-live-render", "Choose a lighting rig"),
    // The Material Editor is no part of the guide's own controls; a saved material is reported as an event.
    ("viewing-material-coefficients", "Type a curve"),
    // The Diagnostics switch is a checkbox of the Optical Diagnostics panel.
    ("viewing-optical-diagnostics", "Switch the diagnostics on"),
    // Dragging the depth handle in Slice cuts the provisional facet in.
    ("viewing-slice", "Cut it in"),
    // Drawing a line across the stone starts the provisional facet.
    ("viewing-slice", "Draw a line"),
    // A click on Flip swaps the cut side.
    ("viewing-slice", "Flip the side"),
    // Keep turns the provisional facet into a tier.
    ("viewing-slice", "Keep the facet"),
    // A click on the Symmetric pill toggles it.
    ("viewing-slice", "Symmetric or single"),
    // Clicking a facet of another tier selects it.
    ("viewing-solid-picking", "Click a different tier"),
    // Clicking a facet of the stone selects its tier.
    ("viewing-solid-picking", "Click a facet"),
    // Clicking a row in the tier list selects the tier.
    ("viewing-solid-picking", "Pick from the list instead"),
    // Dragging the Inclusion Haze slider in the Stone tab.
    ("viewing-stone-effects", "Add inclusion haze"),
    // A switch in the Stone tab's Material Effects card.
    ("viewing-stone-effects", "Frost the girdle"),
    // Dragging the Edge Rounding slider in the Stone tab.
    ("viewing-stone-effects", "Round the edges"),
    // Typing into the Girdle Width field under Size in the Stone tab.
    ("viewing-stone-effects", "Set the girdle width"),
];
