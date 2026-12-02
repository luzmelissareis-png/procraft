# Procreate brush compatibility

What this app does with a Procreate brush file (`.brush`, `.brushset`), setting by setting: what each
property is taken to mean, how it is held, how it is drawn, and what checks it. It is written to be
checked, not to reassure: a row says what has been shown, and where nothing has been shown it says so.

**Nothing here has been run on a phone.** Every check below ran on a computer (the drawing under a
software renderer, no real GPU). A setting's row can say "drawn differently under a finger", which is
shown by drawing; it cannot say "looks like Procreate's", which no check here can show, because there
is no Procreate here to draw a reference stroke. Reading a file without error, or compiling, is not
evidence that a brush is compatible, and this document does not count it as such.

## Words used

Status of a setting:

| Status | Meaning |
| --- | --- |
| Implemented | Read, held by a control of the brush, and used when drawing. |
| Approximated | Read and used, but drawn differently from Procreate in a way that is known and said. |
| Stood in | A picture the file names but does not hold (Procreate ships it): a stand-in is drawn, and the import says so, brush by brush. |
| Held at an end | The file's number is past what the control holds; the control's end is used, and the import says so. |
| Kept, drawing nothing | Held with the brush and written out with it again, but nothing here draws by it. |
| Set aside | Read and not kept, because it is about the file and not about how the brush draws. |
| Lost | Read or present, but not representable: told of in the import report, never silently dropped. |

What has been shown (the evidence a row cites):

| Evidence | Meaning |
| --- | --- |
| Probe | The generated test `procreate_compat` draws with the setting at five places along its range (from three baseline brushes) and the stamps, or the stroke's style as the renderer is handed it, differ. This shows the setting changes something; not that it matches Procreate. |
| Round trip | A test writes the brush out and reads it again; the setting comes back the same. |
| Fixture | A test on a file built inside the test. These run with every `cargo test`. |
| Real file | A test on the real set `gemmsenn most used.brushset`, run on request (they are `#[ignore]`d, so a run that did not name the file cannot look like a pass). |
| None seen | The probe saw no change from this setting. That does not show it does nothing (see "What the probe cannot show"); the row is marked not individually verified. |

## How a file comes in

1. `read_any_brushes` recognises the file by what it holds (a Procreate set or brush, our own, a
   Photoshop `.abr`, a Krita preset), not by its name.
2. A `.brushset` is a zip of one folder per brush and a list (`brushset.plist`). The list decides which
   brushes there are and in which order. Folders it does not name are not brushes: that includes each
   brush's `Reset/` copy and its `Sub01/` dual brush. A name the zip repeats is read as its first entry,
   and told of if the repeats differ (the real file repeats 57 empty marker names; the repeats are
   byte-identical, so they are no conflict).
3. Each brush is read on its own: one that will not read is told of by name, and the rest come in.
4. The result is an import report (`brush_report.rs`): which brushes came in, which stand in for pictures
   the file does not hold, which hold a setting at the end of a control, which settings are lost, and
   which are kept without being drawn. The person is told what is worth telling when the import ends;
   the whole report is in the log (Help, Share log).

Checks: fixtures `a_set_holds_the_brushes_its_list_names_in_its_order_not_the_copies_kept_in_them`,
`a_brush_that_cant_be_read_is_told_of_and_the_rest_still_read`, `a_folder_name_that_leads_out_of_the_file_is_refused`,
`a_folder_the_list_names_twice_is_read_once_and_a_name_the_file_repeats_reads_its_first`,
`a_name_repeated_with_the_same_contents_is_no_conflict_one_with_other_contents_is`;
real file `the_lists_twenty_brushes_come_in_in_the_lists_order_and_nothing_else_does` (20 brushes, in the list's
order, from a zip of 274 entries).

## Combined (dual) brushes

A combined brush is two brushes: the main one and the one in its `Sub01/` folder, drawn together and
combined by a blend mode. Both are read, each with every setting in the tables below; the second is held
as the main one's `secondary`. How the two combine is read from `dualBlendModeExtended` first, and from
`dualBlendMode` if that is not there. A file with both says what the newer key says.

| Number in the file | Read as |
| --- | --- |
| a layer's blend mode number | that mode |
| 3 in `dualBlendMode` (Add) | Normal (a second no longer combines by Add) |
| 19 in either key (the older Darken) | Darken (34 in the newer numbering) |
| the grain's own two modes (Height, Linear Height) | those |
| any other number | Normal, and told of as lost (`dualBlendModeExtended=77 (no such blend mode here...)`) |

The five combined brushes of the real set, and how each combines: Watercolor edge (Normal),
Kombu (Normal), Firetail (Darken), Lineart (Color Dodge), Fahan (Linear Burn). A second that will not read
is told of and the brush goes without one (it is never replaced by a guess).

Rendering: the second stroke is combined on the GPU in bands (`BAND_BYTES`, 32 MiB) in place of a second
full-canvas copy, which is what a combined brush on a 10000 x 10000 canvas needed before. This is
designed for that canvas and checked by the bounded-work tests of the GPU crate (`gpu-memory-fix.md`); it
has not been run on a phone.

Checks: fixtures `a_combined_brush_comes_with_its_second_brush_and_the_way_the_two_combine` (all four ways of
combining the real set uses, written and read back with both brushes),
`the_newer_blend_number_decides_how_a_second_combines_and_the_older_stands_alone` (19 against 34, the newer wins,
neither says nothing), `a_blend_number_no_mode_has_is_told_of_as_lost_and_the_known_ones_are_not`,
`a_dual_brush_that_reads_comes_with_its_brush`, `a_dual_brush_that_wont_read_is_told_of`; real file
`the_five_combined_brushes_come_with_their_second_brush_and_the_files_blend`.

## Spacing, including zero

`plotSpacing` is held as the control `spacing` (the file's number is 2 x control^2.2). **Zero is a valid
spacing**: it reads as the control's least (0), it is not taken for a missing key, and it draws. The
stroke engine puts stamps no closer than a quarter of a pixel apart (and at least 0.5% of the brush's
diameter), so a zero spacing draws a dense, bounded run of stamps and never an endless one: for the
longest stroke the bounds test draws (760 px) the most stamps any setting produced was 2579.

Four brushes of the real set have a zero spacing: Fine Liner, Canvas Texture, Bellerive and Watercolor edge.

Checks: fixture `a_zero_spacing_is_a_valid_one_it_draws_a_bounded_run_of_stamps`, and the all-settings bounds test
`every_setting_at_and_past_its_ends_draws_finite_stamps_in_bounded_number`; real file
`the_four_zero_spacing_brushes_read_as_the_least_spacing_and_draw_bounded_finite_stamps` and
`every_brush_and_every_second_brush_draws_bounded_finite_stamps_under_a_finger_and_a_pen`.

## Pictures: in the file, named only, or absent

A brush's shape, grain, metallic and roughness pictures can be in one of three states, and each is told
apart:

| State | What the file has | What is drawn | What the import says |
| --- | --- | --- | --- |
| In the file | The picture is in the brush's folder (`Shape.png`, `Grain.png`, ...). | The file's own picture. | Nothing, unless it had to be reduced: "2048 px across and kept at 1024 px". |
| Named only | A path names a picture Procreate ships (`Procreate_Library/Kombu_Shape.png`, `Raw-Canvas.jpg`). | A stand-in, chosen by what the picture is for, never by how its name looks, until the picture is supplied (see "Supplying a missing picture" below). | "comes with Procreate and isn't in the file: a stand-in is drawn", for each brush and each picture; and the file names to supply them under. |
| Plain preset | The path names one of Procreate's plain presets (`Brush-Preset-Hard.png`, `-Soft`, `-Medium-Hard`, `-Blank`). | Our plain round brush or no grain, which is what those pictures are. | "is one of Procreate's plain presets: drawn as ours". |
| Absent | No path and no picture. | No picture. | Nothing. |

A similar file name, or a thumbnail, is not taken as proof that a picture is the one a brush wants. A
brush is never given a generic round brush while it is said to be compatible: a brush drawn with a
stand-in is counted as "approximated" in the report, and says so by name. The brush keeps the original
names (`Brush.stock`), so a brush shared again names the same Procreate pictures it was given.

The real set names 18 pictures it does not hold, used 21 times, by 8 of its 20 brushes (the second brush
of a combined brush counts with it):

| Brush | Pictures it names and does not hold |
| --- | --- |
| Bellerive | shape `Procreate_Library/Bellerive_Shape.png` |
| Kombu | shape `Kombu_Shape.png`, grain `Kombu_Grain.png`; second: shape `Kombu_Secondary_Shape.png`, grain `Brush-Preset-Grunge.jpg` |
| Firetail | shape `Firetail_Shape.png`, grain `Brush-Artery-Charcoal-Corse.jpg`; second: shape `Firetail_Shape.png`, grain `Brush-Artery-Willow-Grain.jpg` |
| Lineart | shape `Shearwater_Shape.png`, grain `Shearwater_Grain.png`; second: shape `Shearwater_Secondary_Shape.png` |
| Fahan | shape `Fahan_Shape.png`, grain `Fahan_Grain.png`; second: shape `Fahan_Secondary_Shape.png`, grain `Fahan_Grain.png` |
| Canvas Texture | grain `Raw-Canvas.jpg` |
| Purplestar | shape `Shearwater_Shape.png`, grain `Brush-Pocket-Munched-Paper.png` |
| Spectra | shape `Infrared-Oil.jpg`, grain `Gouache-Wash.jpg` |

(The `Procreate_Library/` folder is part of the first names in the file.) The other twelve brushes either
hold their pictures or name only plain presets. **These eight brushes will not look like Procreate's
until the pictures are supplied**; nothing here can make them identical, and the report says so. The
pictures are Procreate's own and are not in this repository or anywhere this work could reach, so none of
the eight has been drawn with its real pictures.

Pictures are kept once however many brushes use them: the library stores a picture in a file named by
what is in it, so two brushes with the same picture share one file, and each brush keeps its own
inversion (`shapeInverted`, `textureInverted`, ...), scale (`textureScale`) and filtering
(`shapeFilter`, `textureFilter`) as settings of the brush, not of the picture. A picture past 1024 px
across is kept at 1024 px (`FULL_GRAIN_MOST`): all of it that most canvas tiles can use, a little soft
past that, at a quarter of the memory of twice the side. The import says so ("2048 px across and kept at
1024 px"), for the three brushes of the real set that this happens to.

Checks: fixtures `a_stock_picture_the_file_doesnt_hold_reads_as_its_name`,
`an_import_tells_which_brushes_stand_in_for_pictures_the_file_doesnt_hold` (core),
`a_librarys_pictures_are_kept_once_in_files_beside_it_and_come_back` (core); real file
`pictures_the_file_doesnt_hold_are_told_of_brush_by_brush_not_hidden` (counts them per picture and against
the brushes the report says are approximated).

### Supplying a missing picture

A brush that names a picture it does not hold draws with a stand-in until the picture is supplied. To
supply one, import it with the same **Import** button as brushes: a PNG or JPEG file, or a zip of them
(one file at a time is what the phone's picker gives; a zip does many at once). A zip's folders don't
matter, and the clutter a system leaves in a zip (`__MACOSX/`, hidden files, folder entries) is skipped. A
picture is told by what is in the file, not by its ending.

What counts as the same picture is decided by its file name alone, and is stated here, not guessed at:

- The picture's file name has to equal the last part of the name a brush gives it, ignoring capitals
  (`kombu_shape.PNG` for `Procreate_Library/Kombu_Shape.png`). The ending counts: `Kombu_Shape.jpg` is not
  `Kombu_Shape.png`, and neither are `Kombu_Shape (1).png` (a download's duplicate), `Kombu_Shape-1.png`
  or `Kombu.png`. Such a file is not used; the import says no brush names a picture with that file name,
  and lists the pictures still missing under their exact names. (A file name is the only evidence there is
  of what a picture is for; a picture that merely looks right is no proof that it is the same picture.)
- It goes to every brush of the library in use that names that picture, as its shape, grain, metallic or
  roughness (whichever the brush names it for), and to a combined brush's second brush too. No other
  brush is touched.
- What the brush keeps as its own is kept: its inversion of the picture, its scale and its filtering.
  The picture is made into what a brush holds exactly as a picture inside a brush file is, so a brush with
  a supplied picture draws as if its file had held it.
- Nothing checks that the picture is the right one: a wrong picture under the right name is used. The
  import says which brushes took it.
- A picture that cannot be read (damaged, or past the limits: 48 MiB for one picture, and from one zip 128
  pictures and 128 MiB) is not used, and the import says so. A file given no name cannot be matched, and
  the import says that. Supplying a picture again under the same name replaces the earlier one.

What the person is told: which brushes took each picture (and as which kind), the pictures that were not
used and why, and the pictures still missing, by the file names to supply them under. The log (Help →
Share log) has all of it. A brush-set import now also names the missing pictures in the same words.

Details that matter:

- **Sizes.** A brush that drew a plain round tip as its stand-in counts its sizes in another unit than a
  brush with a picture (a round tip covers 81.57% of its square, a picture the whole square). The file's
  sizes are the same number of units either way, so the brush's pixel sizes follow the unit: without
  that, the brush would come out about 18% smaller than its file says.
- **Kept.** A supplied picture is kept with the brush in the library as any picture of the brush's own
  is, and is still there after the app is closed. If it can't be found when the library comes back, the
  stand-in comes back and the brush is no longer called supplied. A brush set aside to reset to takes the
  picture too, so a reset doesn't bring the stand-in back.
- **Written out.** A brush written out again names the picture as its file did (`bundledShapePath`), and
  also carries the supplied picture as its own picture. Read in again it names the picture and has no
  mark of having had one supplied, so the picture has to be supplied again. The same goes for importing
  the original set a second time.
- **Memory and time.** The picture is read once, off the interface's thread, with the library held only
  for a moment to see which inversions of it are wanted; what is kept per picture is a 256 px grey square
  and, for a larger picture, the picture at up to 1024 px across, shared by every brush with the same
  picture.

Not done: choosing by hand which brush a picture is for (rename the file to the name the import lists);
remembering supplied pictures for brushes imported later; telling a wrong picture from a right one.
Not checked: how a brush looks with Procreate's real pictures (they are not available here), and anything
on a phone.

Checks: fixtures `a_picture_goes_to_the_brushes_that_name_it_and_to_no_other`,
`a_similar_name_is_not_taken_for_the_same_picture`, `a_picture_that_cant_be_read_changes_nothing_and_says_so`,
`a_zip_of_pictures_supplies_each_by_its_own_name`, `a_zip_with_no_pictures_and_no_brushes_holds_nothing`,
`a_plain_picture_file_isnt_read_as_a_brush`, `supplied_again_a_picture_replaces_the_one_before`,
`a_supplied_picture_stays_after_the_library_is_kept_and_read_again`,
`a_round_tips_sizes_follow_its_picture_in_the_pictures_unit`,
`a_brush_set_aside_to_reset_to_takes_the_picture_too`,
`a_dual_brushs_second_takes_a_picture_for_its_own_grain_stamp_by_stamp`,
`written_out_a_brush_names_the_picture_as_its_file_did_and_carries_the_picture` and
`the_names_of_the_pictures_brushes_lack_are_listed_once_each_with_the_brushes_that_name_them` (core,
`supplied_pictures.rs`); real file
`a_picture_supplied_under_a_name_the_real_set_gives_reaches_exactly_the_brushes_that_name_it` (made-up
pictures under the real names). Breaking the name matching, the keeping or the size scaling on purpose made
the tests for each fail.

## Input: finger, pen, barrel roll

What each way of drawing gives the engine, and what happens to a setting that needs more than that:

| Input | Pressure | Lean (tilt) and direction (azimuth) | Barrel roll |
| --- | --- | --- | --- |
| Finger | none: it presses fully in every use, whatever the brush's pressure curves; the brush's own touch opacity applies | none (0) | none (0) |
| S Pen (the app's pen input) | yes | yes | **none: Android gives no barrel-roll value, so the app passes 0** |
| A pen that gives roll | yes | yes | yes (the engine accepts it; nothing in the app supplies it today) |

The brush's `shapeRoll` and `shapeAzimuth` settings are kept as the input style ("Touch only",
"Azimuth", "Azimuth and barrel roll"; the roll style wins when both are on). With the roll style on a pen
that gives no roll, the stamp is turned by the direction of the pen alone: the roll adds nothing (0
relative to where the stroke began). Every roll response (colour, size, opacity, bleed, jitter, count,
scatter) therefore sees a roll of 0 on the S Pen: it neither changes during the stroke nor shows in
the picture. A setting that is a response to a roll is marked "roll" in the tables below, which means:
drawing changes only with a pen that gives its roll.

## Memory while importing, previewing and first use

These are bounds, not measurements; the measurements follow.

| What | Bound |
| --- | --- |
| A brush's archive of settings | read at 16 MiB at most |
| An image, packed | 48 MiB at most; one past it is refused, never unpacked |
| A picture, decoded | 256 MiB at most (8192 x 8192 in colour) |
| A set's list | 4 MiB; a folder name 255 characters |
| A zip entry | 1 GiB at most, and a packed entry is unpacked to the size it says, no more |
| A brush made while a set comes in | about 48 MiB held at a time; no more brushes are made side by side than fit in 256 MiB on a phone (1 GiB on a computer): five at once on a phone |
| A grain or a shape picture | kept at 1024 px a side at most; the full-size pixels of a picture bigger than a tile are kept in a file beside the library, and held in memory only until then |
| Settings kept without being used | 96 settings of 16 fields and 256 characters each, per brush; the rest are listed as lost |

Measured on this computer (not a phone): importing the real set, 20 brushes with their 5 second brushes
from a 10 MB file, took 2.3 s in the test and the whole test process peaked at 47 MiB resident, which
includes the test program and the importer's reports. A phone has not been measured. The breadcrumbs of
the log (Help, Share log) record the same on the phone when the person imports.

Checks: fixtures `an_archive_or_an_image_past_the_limits_is_refused_not_unpacked`,
`a_damaged_entry_is_told_of_not_passed_over`, `no_more_settings_are_kept_than_the_limit_and_the_rest_are_listed_as_lost`,
and the engine bounds test; the 10000 x 10000 canvas bounds are in `gpu-memory-fix.md`.

## What the importer reads one to one with a control

Every row is one Procreate key and the control of the brush it is held as. "File holds" says how the
file's number is made from the control's (the importer reads the other way). "Control range" is found by
asking the control with numbers far past both ends. "Drawn differently" is what the probe saw; the
words mean:

- **finger**: the stamps differ under a finger.
- **pen**: the stamps differ under a pen as the S Pen gives it (pressure, lean, direction; no roll).
- **roll**: the stamps differ only under a pen that gives its barrel roll.
- **style**: the stroke's style, as the renderer is handed it, differs (the renderer's shaders draw the
  setting; this shows it reaches them, not how it looks).
- **none seen**: no difference in the probe. Not individually verified.

A setting is **implemented** where the probe saw an effect; where none was seen the status is "read and
held, not individually verified". Every row is covered by the round trip (`a_brush_survives_a_round_trip`,
`a_set_survives_a_round_trip` and the real-file `every_setting_the_file_holds_a_control_for_goes_out_and_comes_back_the_same`) and by
`every_setting_at_and_past_its_ends_draws_finite_stamps_in_bounded_number`; the last column adds the tests
that name the setting.

<!-- BEGIN MEASURED -->
#### Stroke path and stabilization

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `plotSpacing` | `spacing` | 2 × control^2.2 | 0 to 1 | finger, pen, roll | 26, e.g. `controls_round_trip` |
| `plotSpacingJitter` | `spacing_jitter` | control × 10 | -1 to 1 | finger, pen, roll | 5, e.g. `the_studios_dynamics_shape_the_stroke` |
| `plotSpacingVersion` | `spacing_version` | as a whole number | a choice, -1 to 1 | finger, pen, roll | 2, e.g. `spacing_set_in_the_studio_is_spaced_the_current_way` |
| `plotJitter` | `jitter_lateral` | 3 × control^2.2 | -1 to 1 | finger, pen, roll | 15, e.g. `the_studios_dynamics_shape_the_stroke` |
| `plotJitterLongitudinal` | `jitter_linear` | 3 × control^2.2 | -1 to 1 | finger, pen, roll | 12, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsFalloff` | `falloff` | as it is | -1 to 1 | finger, pen, roll, style | 1, e.g. `the_studios_dynamics_shape_the_stroke` |
| `plotSmoothing` | `streamline` | as it is | 0 to 1 | finger, pen, roll | 8, e.g. `controls_round_trip` |
| `dynamicsPressureSmoothing` | `streamline_pressure` | as it is | 0 to 1 | pen, roll | 1, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `plotMovingAverageStabilization` | `stabilization` | as it is | -1 to 1 | finger, pen, roll | 10, e.g. `the_studios_dynamics_shape_the_stroke` |
| `plotFFTSmoothingAmount` | `motion_filtering` | as it is | -1 to 1 | finger, pen, roll | 7, e.g. `a_steady_stroke_goes_where_its_samples_are` |
| `plotFFTSmoothingBias` | `motion_expression` | as it is | -1 to 1 | none seen | none by name |

#### Taper: the pen's, then touch's

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `pencilTaperStartLength` | `pen_taper_start` | as it is | 0 to 1 | pen, roll | 3, e.g. `a_file_without_pen_taper_keys_tapers_a_pen_as_touch` |
| `pencilTaperEndLength` | `pen_taper_end` | as it is | 0 to 1 | pen, roll | 2, e.g. `a_file_without_pen_taper_keys_tapers_a_pen_as_touch` |
| `pencilTaperSize` | `pen_taper_size` | as it is | 0 to 1 | pen, roll | 3, e.g. `controls_round_trip` |
| `pencilTaperOpacity` | `pen_taper_opacity` | as it is | 0 to 1 | pen, roll | 1, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `taperPressure` | `pen_taper_pressure` | as it is | -1 to 1 | pen, roll | 2, e.g. `taper_pressure_fades_a_pens_pressure_into_its_tapers` |
| `pencilTaperShape` | `pen_taper_tip` | as it is | -1 to 1 | pen, roll | 1, e.g. `more_of_the_studios_dynamics_shape_the_stroke` |
| `pencilTaperSizeLinked` | `pen_taper_link` | on or off | a choice, -1 to 1 | none seen | none by name |
| `pencilTipAnimation` | `pen_tip_animation` | on or off | a choice, -1 to 1 | none seen | 3, e.g. `a_pens_tip_shows_tapered_as_it_is_drawn` |
| `taperStartLength` | `touch_taper_start` | as it is | 0 to 1 | finger | 2, e.g. `a_file_without_pen_taper_keys_tapers_a_pen_as_touch` |
| `taperEndLength` | `touch_taper_end` | as it is | 0 to 1 | finger | 2, e.g. `a_file_says_which_taper_it_has_or_has_none` |
| `taperSize` | `touch_taper_size` | as it is | 0 to 1 | finger | 3, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `taperOpacity` | `touch_taper_opacity` | as it is | 0 to 1 | finger | 1, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `taperShape` | `touch_taper_tip` | as it is | -1 to 1 | finger | none by name |
| `taperSizeLinked` | `touch_taper_link` | on or off | a choice, -1 to 1 | none seen | none by name |

#### Shape

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `shapeRollMode` | `relative_to_stroke` | as a whole number | a choice, 0 to 2 | none seen | 2, e.g. `a_pen_turns_the_stamp_as_held_in_place_of_following_the_stroke` |
| `shapeRotation` | `shape_rotation` | as it is | -1 to 1 | finger, pen, roll | 8, e.g. `controls_round_trip` |
| `shapeScatter` | `scatter` | control × 2 | 0 to 1 | finger, pen, roll | 4, e.g. `controls_round_trip` |
| `shapeCountJitter` | `count_jitter` | as it is | -1 to 1 | none seen | 5, e.g. `a_photoshop_presets_scatter_and_jitters_come_with_it` |
| `shapeRandomise` | `randomized` | on or off | a choice, 0 to 1 | finger, pen, roll | 1, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `shapeFlipXJitter` | `flip_x` | on or off | a choice, -1 to 1 | finger, pen, roll | 2, e.g. `a_photoshop_presets_scatter_and_jitters_come_with_it` |
| `shapeFlipYJitter` | `flip_y` | on or off | a choice, -1 to 1 | finger, pen, roll | 2, e.g. `a_photoshop_presets_scatter_and_jitters_come_with_it` |
| `shapeRoundness` | `roundness` | as it is | 0.05 to 1 | finger, pen, roll | 6, e.g. `controls_round_trip` |
| `dynamicsPressureShapeRoundnessMinimum` | `pressure_roundness` | 1 − control | -1 to 1 | pen, roll | 8, e.g. `the_studios_dynamics_shape_the_stroke` |
| `dynamicsTiltShapeRoundnessMinimum` | `tilt_roundness` | 1 − control | -1 to 1 | pen, roll | 5, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `jitterShapeRoundness` | `roundness_jitter_y` | as it is | -1 to 1 | finger, pen, roll | 5, e.g. `roundness_jitter_squeezes_width_and_height_apart` |
| `jitterShapeRoundnessX` | `roundness_jitter_x` | as it is | -1 to 1 | finger, pen, roll | 3, e.g. `roundness_jitter_squeezes_width_and_height_apart` |

#### Grain

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `textureApplication` | `grain_behavior` | as a whole number | a choice, 0 to 1 | style | 8, e.g. `controls_round_trip` |
| `textureMovement` | `grain_movement` | as it is | -1 to 1 | finger, pen, roll | 8, e.g. `a_rolling_grain_stays_put_when_painting_wet` |
| `textureScale` | `grain_scale` | 16 × control² | 0 to 1 | finger, pen, roll, style | 7, e.g. `controls_round_trip` |
| `textureZoom` | `grain_zoom` | as it is | -1 to 1 | finger, pen, roll | 4, e.g. `more_of_the_studios_dynamics_shape_the_stroke` |
| `textureRotation` | `grain_rotation` | as it is | -1 to 1 | finger, pen, roll | 2, e.g. `the_editors_quarter_turns_turn_the_shape_and_the_grain` |
| `grainDepth` | `grain_depth` | as it is | 0 to 1 | pen, roll, style | 8, e.g. `the_key_brushes_keep_their_character` |
| `grainDepthMinimum` | `grain_depth_min` | as it is | -1 to 1 | finger, pen, roll | 5, e.g. `more_of_the_studios_dynamics_shape_the_stroke` |
| `grainDepthJitter` | `grain_depth_jitter` | as it is | -1 to 1 | finger, pen, roll | 4, e.g. `more_of_the_studios_dynamics_shape_the_stroke` |
| `textureOffsetJitter` | `grain_offset_jitter` | on or off | a choice, -1 to 1 | finger, pen, roll | 4, e.g. `a_rolling_grain_stays_put_when_painting_wet` |
| `textureBrightness` | `grain_brightness` | as it is | -1 to 1 | style | 4, e.g. `a_preset_paints_through_the_pattern_it_names` |
| `textureContrast` | `grain_contrast` | as it is | -1 to 1 | style | 3, e.g. `a_preset_paints_through_the_pattern_it_names` |
| `texturizedGrainFollowsCamera` | `grain_follows_camera` | on or off | a choice, -1 to 1 | none seen | none by name |

#### Rendering

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `dynamicsGlazedFlow` | `flow` | as it is | 0 to 1 | finger, pen, roll | 15, e.g. `controls_round_trip` |
| `wetEdgesAmount` | `wet_edges` | as it is | -1 to 1 | style | none by name |
| `burntEdgesAmount` | `burnt_edges` | as it is | -1 to 1 | style | none by name |
| `blendGammaCorrect` | `luminance_blending` | on or off | a choice, -1 to 1 | style | 1, e.g. `luminance_blending_mixes_a_stroke_in_by_squared_colour` |
| `alphaThreshold` | `alpha_threshold` | on or off | a choice, -1 to 1 | style | none by name |
| `alphaThresholdAmount` | `alpha_threshold_amount` | as it is | -1 to 1 | style | none by name |
| `legacyNormalDual` | `classic_combine` | on or off | a choice, -1 to 1 | none seen | none by name |

#### Wet mix

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `dynamicsMix` | `wet_dilution` | as it is | -1 to 1 | style | 6, e.g. `an_old_files_glaze_type_picks_its_rendering_mode` |
| `dynamicsLoad` | `wet_charge` | as it is | -1 to 1 | none seen | 2, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `dynamicsPressureMix` | `wet_attack` | as it is | -1 to 1 | none seen | 5, e.g. `changes_replay_onto_the_shipped_brush` |
| `dynamicsWetAccumulation` | `wet_pull` | as it is | -1 to 1 | none seen | 8, e.g. `controls_round_trip` |
| `dynamicsMixSoftening` | `wet_grade` | as it is | -1 to 1 | none seen | 2, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `dynamicsBlur` | `wet_blur` | as it is | -1 to 1 | none seen | 2, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `dynamicsBlurJitter` | `wet_blur_jitter` | as it is | -1 to 1 | none seen | 2, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `dynamicsWetnessJitter` | `wet_jitter` | as it is | -1 to 1 | none seen | 2, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |

#### Colour dynamics

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `dynamicsJitterHue` | `stamp_hue` | as it is | -1 to 1 | finger, pen, roll | 6, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsJitterSaturation` | `stamp_saturation` | as it is | -1 to 1 | finger, pen, roll | 4, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsJitterLightness` | `stamp_lightness` | as it is | -1 to 1 | finger, pen, roll | 5, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsJitterDarkness` | `stamp_darkness` | as it is | -1 to 1 | finger, pen, roll | 5, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `jitterSecondary` | `stamp_secondary` | as it is | -1 to 1 | finger, pen, roll | 5, e.g. `more_of_the_studios_dynamics_shape_the_stroke` |
| `dynamicsJitterStrokeHue` | `stroke_hue` | as it is | -1 to 1 | finger, pen, roll | none by name |
| `dynamicsJitterStrokeSaturation` | `stroke_saturation` | as it is | -1 to 1 | finger, pen, roll | 1, e.g. `a_krita_brush_turns_mirrors_and_scatters_as_its_preset_says` |
| `dynamicsJitterStrokeLightness` | `stroke_lightness` | as it is | -1 to 1 | finger, pen, roll | none by name |
| `dynamicsJitterStrokeDarkness` | `stroke_darkness` | as it is | -1 to 1 | finger, pen, roll | none by name |
| `jitterStrokeSecondary` | `stroke_secondary` | as it is | -1 to 1 | finger, pen, roll | none by name |
| `dynamicsPressureHue` | `pressure_hue` | as it is | -1 to 1 | finger, pen, roll | 2, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `dynamicsPressureSaturation` | `pressure_saturation` | as it is | -1 to 1 | finger, pen, roll | 2, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `dynamicsPressureBrightness` | `pressure_brightness` | as it is | -1 to 1 | finger, pen, roll | 2, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `dynamicsPressureSecondaryColor` | `pressure_secondary` | as it is | -1 to 1 | finger, pen, roll | 4, e.g. `more_of_the_studios_dynamics_shape_the_stroke` |
| `dynamicsTiltHue` | `tilt_hue` | as it is | -1 to 1 | pen, roll | 3, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsTiltSaturation` | `tilt_saturation` | as it is | -1 to 1 | pen, roll | 3, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsTiltBrightness` | `tilt_brightness` | as it is | -1 to 1 | pen, roll | 3, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsTiltSecondaryColor` | `tilt_secondary` | as it is | -1 to 1 | pen, roll | 3, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsRollHue` | `roll_hue` | as it is | -1 to 1 | none seen | none by name |
| `dynamicsRollSaturation` | `roll_saturation` | as it is | -1 to 1 | none seen | none by name |
| `dynamicsRollBrightness` | `roll_brightness` | as it is | -1 to 1 | none seen | none by name |
| `dynamicsRollSecondaryColor` | `roll_secondary` | as it is | -1 to 1 | none seen | none by name |

#### Dynamics

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `dynamicsSpeedSize` | `speed_size` | as it is | -1 to 1 | finger, pen, roll | 2, e.g. `the_studios_dynamics_shape_the_stroke` |
| `dynamicsSpeedOpacity` | `speed_opacity` | as it is | -1 to 1 | finger, pen, roll | 1, e.g. `a_sub_tools_pen_dynamics_and_its_start_and_end_become_ours` |
| `plotSpacingSpeed` | `speed_spacing` | control × 10 | -1 to 1 | finger, pen, roll | 1, e.g. `spacing_jitter_and_speed_only_widen_the_gaps` |
| `dynamicsJitterSize` | `jitter_size` | as it is | 0 to 1 | finger, pen, roll | 4, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `dynamicsJitterOpacity` | `jitter_opacity` | as it is | 0 to 1 | finger, pen, roll | 4, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |

#### The pen

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `dynamicsPressureSize` | `pressure_size` | as it is | -1 to 1 | pen, roll | 10, e.g. `controls_round_trip` |
| `dynamicsPressureOpacity` | `pressure_opacity` | as it is | -1 to 1 | pen, roll | 6, e.g. `the_key_brushes_keep_their_character` |
| `dynamicsPressureOpacityTransfer` | `pressure_flow` | as it is | -1 to 1 | pen, roll | 9, e.g. `more_of_the_studios_dynamics_shape_the_stroke` |
| `dynamicsPressureBleed` | `pressure_bleed` | 1 × control^2.2 | -1 to 1 | finger, pen, roll | 7, e.g. `more_of_the_studios_dynamics_shape_the_stroke` |
| `dynamicsTiltAngle` | `tilt_angle` | as it is | 0 to 1 | pen, roll | 6, e.g. `controls_round_trip` |
| `opacityTiltAngle` | `opacity_tilt_angle` | as it is | -1 to 1 | none seen | none by name |
| `sizeTiltAngle` | `size_tilt_angle` | as it is | -1 to 1 | pen, roll | 2, e.g. `an_old_file_s_missing_keys_take_the_values_brushes_had_then` |
| `gradationTiltAngle` | `gradation_tilt_angle` | as it is | -1 to 1 | none seen | none by name |
| `bleedTiltAngle` | `bleed_tilt_angle` | as it is | -1 to 1 | none seen | none by name |
| `shapeRoundnessTiltAngle` | `roundness_tilt_angle` | as it is | -1 to 1 | pen, roll | none by name |
| `hueTiltAngle` | `hue_tilt_angle` | as it is | -1 to 1 | pen, roll | none by name |
| `saturationTiltAngle` | `saturation_tilt_angle` | as it is | -1 to 1 | pen, roll | none by name |
| `brightnessTiltAngle` | `brightness_tilt_angle` | as it is | -1 to 1 | pen, roll | none by name |
| `secondaryColorTiltAngle` | `secondary_tilt_angle` | as it is | -1 to 1 | none seen | none by name |

#### Tilt switches: leaning drives the jitter, count or depth (each from its own angle)

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `plotJitterTilt` | `jitter_lateral_tilt` | on or off | a choice, -1 to 1 | none seen | 3, e.g. `tilt_switches_hold_their_controls_back_until_the_pen_leans` |
| `plotJitterTiltAngle` | `jitter_lateral_tilt_angle` | as it is | -1 to 1 | none seen | 2, e.g. `the_linear_jitters_tilt_follows_the_laterals_unless_it_has_its_own` |
| `plotJitterLongitudinalTilt` | `jitter_linear_tilt` | on or off | a choice, -1 to 1 | none seen | 2, e.g. `the_linear_jitters_tilt_follows_the_laterals_unless_it_has_its_own` |
| `plotJitterLongitudinalTiltAngle` | `jitter_linear_tilt_angle` | as it is | -1 to 1 | none seen | 2, e.g. `the_linear_jitters_tilt_follows_the_laterals_unless_it_has_its_own` |
| `shapeCountTilt` | `count_tilt` | on or off | a choice, -1 to 1 | none seen | 2, e.g. `a_studio_slider_has_its_own_pressure_curve_and_tilt` |
| `shapeCountTiltAngle` | `count_tilt_angle` | as it is | -1 to 1 | none seen | none by name |
| `textureDepthTilt` | `grain_depth_tilt` | on or off | a choice, -1 to 1 | pen, roll | 1, e.g. `tilt_switches_hold_their_controls_back_until_the_pen_leans` |
| `textureDepthTiltAngle` | `grain_depth_tilt_angle` | as it is | -1 to 1 | pen, roll | none by name |
| `hueJitterTilt` | `stamp_hue_tilt` | on or off | a choice, -1 to 1 | none seen | 1, e.g. `tilt_switches_hold_their_controls_back_until_the_pen_leans` |
| `hueJitterTiltAngle` | `stamp_hue_tilt_angle` | as it is | -1 to 1 | none seen | none by name |
| `saturationJitterTilt` | `stamp_saturation_tilt` | on or off | a choice, -1 to 1 | none seen | none by name |
| `saturationJitterTiltAngle` | `stamp_saturation_tilt_angle` | as it is | -1 to 1 | none seen | none by name |
| `lightnessJitterTilt` | `stamp_lightness_tilt` | on or off | a choice, -1 to 1 | none seen | none by name |
| `lightnessJitterTiltAngle` | `stamp_lightness_tilt_angle` | as it is | -1 to 1 | none seen | none by name |
| `darknessJitterTilt` | `stamp_darkness_tilt` | on or off | a choice, -1 to 1 | none seen | none by name |
| `darknessJitterTiltAngle` | `stamp_darkness_tilt_angle` | as it is | -1 to 1 | none seen | none by name |
| `secondaryColorJitterTilt` | `stamp_secondary_tilt` | on or off | a choice, -1 to 1 | none seen | none by name |
| `secondaryColorJitterTiltAngle` | `stamp_secondary_tilt_angle` | as it is | -1 to 1 | none seen | none by name |
| `attackTilt` | `attack_tilt` | on or off | a choice, -1 to 1 | finger, pen, roll | 1, e.g. `the_wet_attack_follows_the_pressure_and_its_tilt_switch` |
| `attackTiltAngle` | `attack_tilt_angle` | as it is | -1 to 1 | finger, pen, roll | none by name |

#### The barrel roll's switch for the attack, as `attackTilt` is the tilt's

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `attackRoll` | `attack_roll` | on or off | a choice, -1 to 1 | none seen | 2, e.g. `keys_a_brush_file_has_that_nothing_draws_yet_are_kept_and_written_again` |
| `dynamicsTiltShapeRoundness` | `tilt_roundness_max` | as it is | -1 to 1 | finger, pen, roll | 1, e.g. `the_tilt_s_roundness_holds_only_where_the_tilt_acts` |

#### Pressure's size: kept for a brush shared again, not drawn

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `dynamicsPressureShapeRoundness` | `pressure_roundness_max` | as it is | -1 to 1 | none seen | 2, e.g. `keys_a_brush_file_has_that_nothing_draws_yet_are_kept_and_written_again` |
| `maxPressureSizeClamped` | `pressure_size_clamped` | on or off | a choice, -1 to 1 | none seen | 2, e.g. `keys_a_brush_file_has_that_nothing_draws_yet_are_kept_and_written_again` |
| `dynamicsTiltOpacity` | `tilt_opacity` | as it is | 0 to 1 | pen, roll | 4, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsTiltGradation` | `tilt_gradation` | as it is | -1 to 1 | pen, roll | 5, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsTiltBleed` | `tilt_bleed` | 1 × control^2.2 | -1 to 1 | pen, roll | 4, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsTiltSize` | `tilt_size` | as it is | 0 to 1 | pen, roll | 5, e.g. `every_slider_tilt_is_a_control_the_brush_keeps` |
| `dynamicsTiltCompression` | `tilt_size_compression` | as it is | -1 to 1 | pen, roll | 2, e.g. `a_leaning_pen_grows_across_the_stroke_shades_and_rounds_the_stamp` |
| `dynamicsRollSize` | `roll_size` | as it is | -1 to 1 | none seen | 1, e.g. `what_a_file_holds_that_nothing_reads_is_kept_and_written_out_again` |
| `dynamicsRollOpacity` | `roll_opacity` | as it is | -1 to 1 | none seen | none by name |
| `dynamicsRollBleed` | `roll_bleed` | as it is | -1 to 1 | none seen | none by name |
| `hoverOutline` | `cursor_outline` | as a whole number | a choice, 0 to 2 | none seen | 1, e.g. `choices_of_three_keep_their_last` |
| `hoverPressure` | `hover_pressure` | as it is | -1 to 1 | none seen | none by name |
| `hoverFill` | `hover_fill` | a choice of three, the last two the other way round | a choice, 0 to 2 | none seen | 1, e.g. `choices_of_three_keep_their_last` |

#### Properties and preview

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `oriented` | `orient_to_screen` | on or off | a choice, -1 to 1 | none seen | 2, e.g. `a_brush_oriented_to_the_screen_turns_back_with_the_canvas` |
| `dynamicsSmudgeAccumulation` | `smudge_pull` | as it is | -1 to 1 | style | 5, e.g. `controls_round_trip` |
| `maxOpacity` | `max_opacity` | as it is | 0 to 1 | finger, pen, roll | 3, e.g. `controls_round_trip` |
| `minOpacity` | `min_opacity` | as it is | 0 to 1 | finger, pen, roll | 2, e.g. `brushes_set_anyhow_paint_smudge_and_erase_without_errors` |
| `stamp` | `preview_stamp` | on or off | a choice, -1 to 1 | none seen | 1, e.g. `a_stamp_preview_shows_the_stamp_alone` |
| `previewSize` | `preview_size` | as it is | -1 to 1 | none seen | 4, e.g. `a_stamp_preview_shows_the_stamp_alone` |
| `previewPressureMinimum` | `preview_pressure_min` | as it is | -1 to 1 | none seen | 1, e.g. `dump_brush_strokes` |
| `previewPressureScale` | `preview_pressure_scale` | control × 2 | -1 to 1 | none seen | 1, e.g. `dump_brush_strokes` |
| `previewWetMixEnabled` | `preview_wet_mix` | on or off | a choice, -1 to 1 | none seen | 1, e.g. `a_preview_mixes_wet_only_where_the_brush_says_it_does` |
| `previewTiltEnabled` | `preview_tilt` | on or off | a choice, -1 to 1 | none seen | none by name |

#### The grain is

| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |
| --- | --- | --- | --- | --- | --- |
| `metallicAmount` | `metallic_amount` | as it is | -1 to 1 | none seen | 4, e.g. `a_brush_survives_a_round_trip` |
| `metallicScale` | `metallic_scale` | 16 × control² | -1 to 1 | none seen | 2, e.g. `a_brush_survives_a_round_trip` |
| `roughnessAmount` | `roughness_amount` | as it is | -1 to 1 | none seen | 5, e.g. `a_brush_survives_a_round_trip` |
| `roughnessScale` | `roughness_scale` | 16 × control² | -1 to 1 | none seen | 1, e.g. `a_brush_survives_a_round_trip` |
| `heightAmount` | `height_amount` | as it is | -1 to 1 | none seen | none by name |
| `heightScale` | `height_scale` | 16 × control² | -1 to 1 | none seen | none by name |
| `dynamicsPressureSizeSpeed` | `pressure_size_response` | as it is | -1 to 1 | pen, roll | 1, e.g. `an_old_file_s_missing_keys_take_the_values_brushes_had_then` |
| `dynamicsPressureOpacitySpeed` | `pressure_opacity_response` | as it is | -1 to 1 | pen, roll | 1, e.g. `an_old_file_s_missing_keys_take_the_values_brushes_had_then` |
| `dynamicsPressureBleedSpeed` | `pressure_bleed_response` | as it is | -1 to 1 | pen, roll | 1, e.g. `an_old_file_s_missing_keys_take_the_values_brushes_had_then` |
| `dynamicsPressureResponse` | `pressure_roundness_response` | as it is | -1 to 1 | pen, roll | 1, e.g. `an_old_file_s_missing_keys_take_the_values_brushes_had_then` |
| `previewTiltAngleOffset` | `preview_tilt_offset` | as it is | -1 to 1 | none seen | 2, e.g. `dump_brush_strokes` |

<!-- END MEASURED -->

### A number past the end of its control

A file can hold a number past what a control reaches: in the real set, Canvas Texture's lateral and
linear jitter are 13.784, which is 200% of a control that ends at 100% (3 in the file). The control holds
its end and the brush draws with that: the import says, for each such brush, `plotJitter is 13.784 in the
file, past the end of this app's control for it: held at 3`, and counts it as "asks for a setting past the
end" (not as a stand-in). Whether Procreate allows 200% here is not known: its handbook gives no
maximum, so the app's range was not widened on a guess. The original number is not kept: a brush
written out again carries the control's end.

Checks: fixtures `a_number_past_the_end_of_its_control_is_told_of_and_the_ends_themselves_are_not` (engine), `a_setting_past_the_end_of_its_control_is_drawn_at_the_end_and_told_of` (core); real file
`a_setting_past_the_end_of_its_control_is_told_of_and_held_at_the_end` (exactly Canvas Texture's two jitters, and nothing else in the set).

## Pressure curves

A curve is read as points and drawn through. The curves of the pen's overall response, its size and its
opacity are read from their own keys, the others from these (the key is the file's, the curve is the
control's use of the pressure it shapes):

<!-- BEGIN CURVES -->
| Key | Curve |
| --- | --- |
| `dynamicsPressurePlotJitterCurve` | LateralJitter |
| `dynamicsPressurePlotJitterLongitudinalCurve` | LinearJitter |
| `dynamicsPressureStampCountCurve` | Count |
| `dynamicsPressureStampCountJitterCurve` | CountJitter |
| `dynamicsPressureSizeJitterCurve` | SizeJitter |
| `dynamicsPressureOpacityJitterCurve` | OpacityJitter |
| `dynamicsPressureShapeScatterCurve` | Scatter |
| `dynamicsPressureShapeRoundessVerticalJitterCurve` | RoundnessJitterY |
| `dynamicsPressureShapeRoundessHorizontalJitterCurve` | RoundnessJitterX |
| `dynamicsPressureGrainMovementCurve` | GrainMovement |
| `dynamicsPressureGrainScaleCurve` | GrainScale |
| `dynamicsPressureGrainZoomCurve` | GrainZoom |
| `dynamicsPressureGrainDepthCurve` | GrainDepth |
| `dynamicsPressureGrainDepthJitterCurve` | GrainDepthJitter |
| `dynamicsPressureGradeCurve` | WetGrade |
| `dynamicsPressureBlurCurve` | WetBlur |
| `dynamicsPressureBlurJitterCurve` | WetBlurJitter |
| `dynamicsPressureWetnessCurve` | WetnessJitter |
| `dynamicsPressureHueCurve` | Hue |
| `dynamicsPressureSaturationCurve` | Saturation |
| `dynamicsPressureBrightnessCurve` | Brightness |
| `dynamicsPressureSecondaryColorCurve` | Secondary |
| `dynamicsPressureHueJitterCurve` | HueJitter |
| `dynamicsPressureSaturationJitterCurve` | SaturationJitter |
| `dynamicsPressureLightnessJitterCurve` | LightnessJitter |
| `dynamicsPressureDarknessJitterCurve` | DarknessJitter |
| `dynamicsPressureSecondaryColorJitterCurve` | SecondaryJitter |
| `dynamicsPressureTransferModulationCurve` | Flow |
| `dynamicsPressureBleedCurve` | Bleed |
| `dynamicsPressureShapeRoundnessCurve` | Roundness |
| `dynamicsPressureDilutionCurve` | Dilution |
| `dynamicsPressureCharge` | Charge |
| `dynamicsPressureAttackCurve` | Attack |
| `dynamicsPressureWetPullCurve` | WetPull |
| `dynamicsPressureSmudgePullCurve` | SmudgePull |
| `dynamicsPressurePlotSpacingJitter` | SpacingJitter |

<!-- END CURVES -->

Checks: fixture `pressure_curves_survive_a_round_trip_straight_ones_too`; the curves of the real set are read
(no key is reported lost).

## Keys handled one by one

These are the other keys a file holds, and what is done with each. "Fixture" and "real file" are as
above.

| Keys | What they are | How they are read and kept | Status | Evidence |
| --- | --- | --- | --- | --- |
| `name`, `authorName` | The brush's name and its maker's name | The name is the brush's; the maker is kept with its picture and signature and written back out | Implemented | Real file (names and order); fixture `a_brush_keeps_its_maker_and_a_reset_point` (core) |
| `version`, `creationDate`, `color`, `importedFromABR`, `previewRenderDisabled` | Facts about the file and its preview, not about how the brush draws | Asked for (so not counted as lost) and set aside; a brush written out says version 4 and none of the others | Set aside | Real file: nothing reported lost |
| `maxSize`, `minSize` | The largest and smallest the size slider reaches for this brush | Kept as the brush's size range; a size past what the controls reach is kept to their end | Implemented | Fixture `a_size_past_what_the_controls_reach_is_kept_to_their_end` |
| `paintSize`, `paintOpacity`, `smudgeSize`, `smudgeOpacity`, `eraseSize`, `eraseOpacity` | Where the size and opacity sliders stand when the brush is picked for painting, smudging and erasing | Kept per tool; the size as the slider's place (to the power of its curve) | Implemented | Real file (read; no key lost); not individually verified |
| `savedPaintSizes`, `savedPaintOpacities`, `savedSmudgeSizes`, `savedSmudgeOpacities`, `savedEraseSizes`, `savedEraseOpacities` | The sliders' saved notches | Kept per tool | Implemented | Round trip `a_brush_survives_a_round_trip` (sizes) |
| `bundledShapePath`, `bundledGrainPath`, `bundledMetallicPath`, `bundledRoughnessPath` | Which picture the shape, grain, metallic and roughness use: the one in the brush's folder, or the name of one Procreate ships | See Pictures above | Implemented when the picture is in the file; Stood in when it is only named | See Pictures |
| `shapeInverted`, `textureInverted`, `metallicGrainInverted`, `roughnessGrainInverted` | Whether each picture is used inverted | Kept with each brush, not with the picture (two brushes may share a picture and invert it differently) | Implemented | Real file; fixture `an_old_file_s_canvas_grain_turns_a_quarter_round_and_isnt_inverted` |
| `shapeFilter`, `shapeFilterMode`, `textureFilter`, `textureFilterMode` | How a picture is filtered when it is scaled: none, classic or improved | One choice for the shape and one for the grain (`shape_filtering`, `grain_filtering`); the kind counts only with the filter on | Implemented | Real file (neither key is reported lost) |
| `shapeOrientation`, `textureOrientation`, `grainOrientation` | The editors' turns of the pictures (none, a half turn, a quarter turn either way) | The grain's turn is kept (`grain_turn`, in half turns); the shape's is added to its angle; an older file with a canvas-fixed grain has that grain turned a quarter | Implemented | Fixtures `the_editors_quarter_turns_turn_the_shape_and_the_grain`, `an_old_file_s_canvas_grain_turns_a_quarter_round_and_isnt_inverted` |
| `shapeAngle` | The shape picture's own angle | Kept (`shape_angle`), with the editor's turn added | Implemented | Round trip |
| `shapeCount` | How many stamps are put down at each step | `stamp_count`, as stored | Implemented | Fixture `stamp_counts_read_as_stored` |
| `shapeRoll`, `shapeAzimuth` | Whether the stamp turns with the pen's direction, or with its barrel roll as well | The input style (see Input above); the roll style wins | Implemented; the roll has no input on the S Pen | Fixture (written and read: `the_rolls_attack_and_the_pressures_roundness_and_size_switch_go_out_again`) |
| `blendMode`, `extendedBlend`, `extendedBlend2` | How the stroke blends with the layer: the layers' modes, and Behind (18) | The newest key first; Behind kept as a brush mode; a number no mode has reads as Normal and is listed as lost | Implemented | Fixtures `behind_survives_a_round_trip`, `a_blend_number_no_mode_has_is_told_of_as_lost_and_the_known_ones_are_not` |
| `burntEdgesBlendMode`, `burntEdgesBlendModeExtended` | How the burnt edges blend | As the stroke's blend | Implemented | As above |
| `grainBlendMode`, `grainBlendModeExtended` | How the grain blends: the layers' modes, and the grain's own Height and Linear Height | The newest key first; the older Darken (19) is Darken | Implemented | Fixture `grain_blend_modes_survive_a_round_trip` |
| `dualBlendMode`, `dualBlendModeExtended` | How a combined brush's two strokes combine | See Combined brushes | Implemented | Fixtures and real file, see Combined brushes |
| `renderingRecursiveMixing`, `renderingMaxTransfer`, `renderingModulatedTransfer`, `dynamicsRenderType`, `dynamicsGlazeType`, `dynamicsGlaze` | The rendering mode: three switches in newer files; a kind number or a glaze flag in older ones | One choice among the six modes the studio lists; an older file's kind picks its mode, and the wet mix is kept only by the fourth kind and by a brush that does not glaze | Implemented | Fixture `an_old_files_glaze_type_picks_its_rendering_mode` |
| `taperVersion` | Which taper the brush has: the classic or the newer | `classic_taper`; a file with a taper and no version has the classic one | Implemented | Fixtures `a_file_says_which_taper_it_has_or_has_none`, `a_brush_that_doesnt_say_which_taper_it_has_is_written_with_the_newer_one` |
| `dynamicsPressureSpeed` | Older files: one speed for every use of the pressure | Sets the four response controls (size, opacity, bleed, roundness) | Implemented | Fixture `an_old_file_s_missing_keys_take_the_values_brushes_had_then` |
| `dynamicsPressureOverall`, `dynamicsPressureSizeCurve`, `dynamicsPressureOpacityCurve` | The pen's overall response curve, and the size's and the opacity's | Read as points; a straight one is not kept | Implemented | Fixture `pressure_curves_survive_a_round_trip_straight_ones_too` |
| `attackRollParameters`, `dynamicsRollBleedParameters`, `dynamicsRollBrightnessParameters`, `dynamicsRollHueParameters`, `dynamicsRollOpacityParameters`, `dynamicsRollSaturationParameters`, `dynamicsRollSecondaryColorParameters`, `dynamicsRollSizeParameters`, `plotJitterLongitudinalRollParameters`, `plotJitterRollParameters`, `shapeCountRollParameters`, `shapeScatterRollParameters` | The barrel-roll responses of the newer brushes: parameter objects | Kept with each brush as the file had them, and written out again; no control here is for them (see Input: the S Pen gives no roll) | Kept, drawing nothing | Fixture `what_a_file_holds_that_nothing_reads_is_kept_and_written_out_again`; real file `settings_no_control_here_is_for_are_kept_not_lost_and_go_out_with_the_brush_again` (all 16 in all 25 brush files) |
| `plotJitterLongitudinalRoll`, `plotJitterRoll`, `shapeCountRoll`, `shapeScatterRoll` | Switches for those roll responses | As above | Kept, drawing nothing | As above |
| `bundledHeightPath` | A height picture for newer brushes (null in the real set) | Kept as the file had it (a null) and written out again; nothing here draws by a height picture | Kept, drawing nothing | As above |

Anything else a file holds is kept with the brush if it is a plain value (a number, a switch, a word, or an
object of those; up to 96 per brush), written out again, and listed in the report as "kept, drawing
nothing here"; what cannot be kept is listed as lost. In the real set nothing is lost.

## What the probe cannot show

A setting marked "none seen" may still act: only alongside other settings than the baselines have on,
or in the renderer's shaders in a way the style it is handed does not show, or in a way a short stroke
does not reach. It may also do nothing here (a barrel-roll response on a pen that gives no roll; a
setting of Procreate's that has no counterpart). The table does not say which. Where the probe saw
nothing, no claim of compatibility is made.

Not checked at all: how any stroke looks against Procreate's; paint behaviour (watercolor mixing, wet
edges) against Procreate's; a phone's memory, speed or stability on a brush from this set. The unsupported
or approximated list is in the next section.

## Summary: implemented, approximated, unsupported, blocked

**Implemented (drawn here, shown to differ in the probe):** the settings of the measured tables above that
say finger, pen, roll or style; spacing including zero; both brushes of a combined brush and how they
combine; the sizes, sliders and notches; the blend modes; the grain's and the shape's inversion,
filtering, turns and angle; the rendering modes; tapers; the input styles.

**Approximated:** a brush whose pictures stand in (8 of the 20 brushes of the real set); a setting held
at the end of a control (Canvas Texture's two jitters); a Photoshop preset's size and spacing (a
conversion, not Procreate's).

**Unsupported:** a height picture (`bundledHeightPath`); barrel-roll responses on a pen that gives no roll
(kept and written back, drawing nothing; nothing in the app supplies a roll today); a blend number no mode
here has (read as Normal, and told of as lost); an outside brush engine's data (kept with the brush and
written back, not run).

**Blocked by missing pictures:** the eight brushes listed under Pictures. They draw with stand-ins until
the pictures are supplied (a picture file, or a zip of them, imported by the exact file name the brushes
give; see "Supplying a missing picture"). Procreate's own pictures are not available here, so this has been
checked with made-up pictures only. Nothing here can recover a picture that is neither in the file nor
supplied.

**Not individually verified:** every "none seen" row above, and the look of any brush against Procreate's.
