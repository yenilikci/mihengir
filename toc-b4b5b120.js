// Populate the sidebar
//
// This is a script, and not included directly in the page, to control the total size of the book.
// The TOC contains an entry for each page, so if each page includes a copy of the TOC,
// the total size of the page becomes O(n**2).
class MDBookSidebarScrollbox extends HTMLElement {
    constructor() {
        super();
    }
    connectedCallback() {
        this.innerHTML = '<ol class="chapter"><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="introduction.html">Introduction</a></span></li><li class="chapter-item expanded "><li class="part-title">Tutorials</li></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="tutorials/index.html"><strong aria-hidden="true">1.</strong> Tutorials</a></span></li><li class="chapter-item expanded "><li class="part-title">How-to guides</li></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="how-to/index.html"><strong aria-hidden="true">2.</strong> How-to guides</a></span></li><li class="chapter-item expanded "><li class="part-title">Reference</li></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="reference/index.html"><strong aria-hidden="true">3.</strong> Reference</a></span><ol class="section"><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="reference/cli.html"><strong aria-hidden="true">3.1.</strong> Command line</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="reference/mcp.html"><strong aria-hidden="true">3.2.</strong> MCP server</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="reference/cheat-sheet.html"><strong aria-hidden="true">3.3.</strong> Cheat sheet</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="reference/builtins.html"><strong aria-hidden="true">3.4.</strong> Builtins</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="reference/examples.html"><strong aria-hidden="true">3.5.</strong> Examples</a></span></li></ol><li class="chapter-item expanded "><li class="part-title">Explanation</li></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="explanation/index.html"><strong aria-hidden="true">4.</strong> Explanation</a></span><ol class="section"><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="explanation/plan.html"><strong aria-hidden="true">4.1.</strong> Project plan</a></span></li></ol><li class="chapter-item expanded "><li class="part-title">Decisions</li></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/index.html"><strong aria-hidden="true">5.</strong> Architecture decision records</a></span><ol class="section"><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0001-record-architecture-decisions.html"><strong aria-hidden="true">5.1.</strong> 0001 Record architecture decisions</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0002-scope-of-milestone-m0.html"><strong aria-hidden="true">5.2.</strong> 0002 Scope of milestone M0</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0003-tolerance-calibration-and-dimensionless-values.html"><strong aria-hidden="true">5.3.</strong> 0003 Tolerance calibration and dimensionless values</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0004-boolean-engine-decision-gate.html"><strong aria-hidden="true">5.4.</strong> 0004 Boolean engine decision gate</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0005-publish-only-from-a-public-repository.html"><strong aria-hidden="true">5.5.</strong> 0005 Publish only from a public repository</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0006-b-rep-topology-representation.html"><strong aria-hidden="true">5.6.</strong> 0006 B-rep topology representation</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0007-tessellation-method-and-proxy-size.html"><strong aria-hidden="true">5.7.</strong> 0007 Tessellation method and proxy triangle size</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0008-mass-properties-and-shell-orientation.html"><strong aria-hidden="true">5.8.</strong> 0008 Mass properties and shell orientation</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0009-stl-and-glb-export.html"><strong aria-hidden="true">5.9.</strong> 0009 STL and GLB export</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0010-deterministic-raster-renderer.html"><strong aria-hidden="true">5.10.</strong> 0010 Deterministic raster renderer</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0011-planar-boolean-pipeline.html"><strong aria-hidden="true">5.11.</strong> 0011 Planar boolean pipeline</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0012-cone-inner-integrals-start-on-the-face.html"><strong aria-hidden="true">5.12.</strong> 0012 Cone inner integrals start on the face</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0013-self-intersection-and-containment-checks.html"><strong aria-hidden="true">5.13.</strong> 0013 Self-intersection and containment checks</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0014-curved-boolean-pipeline.html"><strong aria-hidden="true">5.14.</strong> 0014 Curved boolean pipeline</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0015-near-offset-planar-booleans.html"><strong aria-hidden="true">5.15.</strong> 0015 Near-offset planar booleans</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0016-remaining-near-offset-cases.html"><strong aria-hidden="true">5.16.</strong> 0016 Remaining near-offset cases</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0017-touching-faces-are-not-intersections.html"><strong aria-hidden="true">5.17.</strong> 0017 Touching faces are not intersections</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0018-start-releases-when-the-maintainer-enables-them.html"><strong aria-hidden="true">5.18.</strong> 0018 Start releases when the maintainer enables them</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0019-disclose-ai-assistance-in-one-line.html"><strong aria-hidden="true">5.19.</strong> 0019 Disclose AI assistance in one line</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0020-run-the-full-corpus-in-ci.html"><strong aria-hidden="true">5.20.</strong> 0020 Run the full corpus in CI</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0021-accept-m1-with-pinned-typed-errors.html"><strong aria-hidden="true">5.21.</strong> 0021 Accept M1 with pinned typed errors</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0022-feature-graph-and-evaluator.html"><strong aria-hidden="true">5.22.</strong> 0022 Feature graph and evaluator</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0023-starlark-front-end.html"><strong aria-hidden="true">5.23.</strong> 0023 Starlark front-end</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0024-curved-faces-cut-through-their-axis.html"><strong aria-hidden="true">5.24.</strong> 0024 Curved faces cut through their axis</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0025-names-and-rules-of-the-builtins.html"><strong aria-hidden="true">5.25.</strong> 0025 Names and rules of the builtins</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0027-boundaries-that-touch-themselves.html"><strong aria-hidden="true">5.26.</strong> 0027 Boundaries that touch themselves</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0028-session-and-report.html"><strong aria-hidden="true">5.27.</strong> 0028 Session and report</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0029-command-line-tool.html"><strong aria-hidden="true">5.28.</strong> 0029 Command-line tool</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0031-mcp-server.html"><strong aria-hidden="true">5.29.</strong> 0031 MCP server</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0032-tangent-edges-of-an-operand.html"><strong aria-hidden="true">5.30.</strong> 0032 Tangent edges of an operand</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0033-acceptance-of-m2.html"><strong aria-hidden="true">5.31.</strong> 0033 Acceptance of M2</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0034-balls-cut-through-both-poles.html"><strong aria-hidden="true">5.32.</strong> 0034 Balls cut through both poles</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0035-faces-that-fall-into-parts.html"><strong aria-hidden="true">5.33.</strong> 0035 Faces that fall into parts</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0036-sketch-profiles-and-extrude.html"><strong aria-hidden="true">5.34.</strong> 0036 Sketch profiles and extrude</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0037-check-bodies-with-small-arcs.html"><strong aria-hidden="true">5.35.</strong> 0037 Check bodies with small arcs</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0038-revolve.html"><strong aria-hidden="true">5.36.</strong> 0038 Revolve</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0039-closed-tangent-edges.html"><strong aria-hidden="true">5.37.</strong> 0039 Closed tangent edges</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0040-mirror-patterns-and-holes.html"><strong aria-hidden="true">5.38.</strong> 0040 Mirror, patterns and ready-made holes</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0041-sweep-and-loft.html"><strong aria-hidden="true">5.39.</strong> 0041 Sweep and loft</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0042-threads.html"><strong aria-hidden="true">5.40.</strong> 0042 Threads</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0043-text-outlines.html"><strong aria-hidden="true">5.41.</strong> 0043 Text outlines</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0044-m3-reference-parts.html"><strong aria-hidden="true">5.42.</strong> 0044 Reference parts for M3</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0045-stable-face-identity.html"><strong aria-hidden="true">5.43.</strong> 0045 Stable face identity across edits</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0046-parallel-corpus.html"><strong aria-hidden="true">5.44.</strong> 0046 Parallel case ranges for the robustness corpus</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0047-stable-edge-identity.html"><strong aria-hidden="true">5.45.</strong> 0047 Stable edge identity between faces</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0048-script-selectors.html"><strong aria-hidden="true">5.46.</strong> 0048 Script selectors for faces and shared edges</a></span></li><li class="chapter-item expanded "><span class="chapter-link-wrapper"><a href="adr/0050-first-release-before-m8.html"><strong aria-hidden="true">5.47.</strong> 0050 First release before milestone M8</a></span></li></ol></li></ol>';
        // Set the current, active page, and reveal it if it's hidden
        let current_page = document.location.href.toString().split('#')[0].split('?')[0];
        if (current_page.endsWith('/')) {
            current_page += 'index.html';
        }
        const links = Array.prototype.slice.call(this.querySelectorAll('a'));
        const l = links.length;
        for (let i = 0; i < l; ++i) {
            const link = links[i];
            const href = link.getAttribute('href');
            if (href && !href.startsWith('#') && !/^(?:[a-z+]+:)?\/\//.test(href)) {
                link.href = path_to_root + href;
            }
            // The 'index' page is supposed to alias the first chapter in the book.
            // Check both with and without the '.html' suffix to be robust against pretty URLs
            if (link.href.replace(/\.html$/, '') === current_page.replace(/\.html$/, '')
                || i === 0
                && path_to_root === ''
                && current_page.endsWith('/index.html')) {
                link.classList.add('active');
                let parent = link.parentElement;
                while (parent) {
                    if (parent.tagName === 'LI' && parent.classList.contains('chapter-item')) {
                        parent.classList.add('expanded');
                    }
                    parent = parent.parentElement;
                }
            }
        }
        // Track and set sidebar scroll position
        this.addEventListener('click', e => {
            if (e.target.tagName === 'A') {
                const clientRect = e.target.getBoundingClientRect();
                const sidebarRect = this.getBoundingClientRect();
                sessionStorage.setItem('sidebar-scroll-offset', clientRect.top - sidebarRect.top);
            }
        }, { passive: true });
        const sidebarScrollOffset = sessionStorage.getItem('sidebar-scroll-offset');
        sessionStorage.removeItem('sidebar-scroll-offset');
        if (sidebarScrollOffset !== null) {
            // preserve sidebar scroll position when navigating via links within sidebar
            const activeSection = this.querySelector('.active');
            if (activeSection) {
                const clientRect = activeSection.getBoundingClientRect();
                const sidebarRect = this.getBoundingClientRect();
                const currentOffset = clientRect.top - sidebarRect.top;
                this.scrollTop += currentOffset - parseFloat(sidebarScrollOffset);
            }
        } else {
            // scroll sidebar to current active section when navigating via
            // 'next/previous chapter' buttons
            const activeSection = document.querySelector('#mdbook-sidebar .active');
            if (activeSection) {
                activeSection.scrollIntoView({ block: 'center' });
            }
        }
        // Toggle buttons
        const sidebarAnchorToggles = document.querySelectorAll('.chapter-fold-toggle');
        function toggleSection(ev) {
            ev.currentTarget.parentElement.parentElement.classList.toggle('expanded');
        }
        Array.from(sidebarAnchorToggles).forEach(el => {
            el.addEventListener('click', toggleSection);
        });
    }
}
window.customElements.define('mdbook-sidebar-scrollbox', MDBookSidebarScrollbox);


// ---------------------------------------------------------------------------
// Support for dynamically adding headers to the sidebar.

(function() {
    // This is used to detect which direction the page has scrolled since the
    // last scroll event.
    let lastKnownScrollPosition = 0;
    // This is the threshold in px from the top of the screen where it will
    // consider a header the "current" header when scrolling down.
    const defaultDownThreshold = 150;
    // Same as defaultDownThreshold, except when scrolling up.
    const defaultUpThreshold = 300;
    // The threshold is a virtual horizontal line on the screen where it
    // considers the "current" header to be above the line. The threshold is
    // modified dynamically to handle headers that are near the bottom of the
    // screen, and to slightly offset the behavior when scrolling up vs down.
    let threshold = defaultDownThreshold;
    // This is used to disable updates while scrolling. This is needed when
    // clicking the header in the sidebar, which triggers a scroll event. It
    // is somewhat finicky to detect when the scroll has finished, so this
    // uses a relatively dumb system of disabling scroll updates for a short
    // time after the click.
    let disableScroll = false;
    // Array of header elements on the page.
    let headers;
    // Array of li elements that are initially collapsed headers in the sidebar.
    // I'm not sure why eslint seems to have a false positive here.
    // eslint-disable-next-line prefer-const
    let headerToggles = [];
    // This is a debugging tool for the threshold which you can enable in the console.
    let thresholdDebug = false;

    // Updates the threshold based on the scroll position.
    function updateThreshold() {
        const scrollTop = window.pageYOffset || document.documentElement.scrollTop;
        const windowHeight = window.innerHeight;
        const documentHeight = document.documentElement.scrollHeight;

        // The number of pixels below the viewport, at most documentHeight.
        // This is used to push the threshold down to the bottom of the page
        // as the user scrolls towards the bottom.
        const pixelsBelow = Math.max(0, documentHeight - (scrollTop + windowHeight));
        // The number of pixels above the viewport, at least defaultDownThreshold.
        // Similar to pixelsBelow, this is used to push the threshold back towards
        // the top when reaching the top of the page.
        const pixelsAbove = Math.max(0, defaultDownThreshold - scrollTop);
        // How much the threshold should be offset once it gets close to the
        // bottom of the page.
        const bottomAdd = Math.max(0, windowHeight - pixelsBelow - defaultDownThreshold);
        let adjustedBottomAdd = bottomAdd;

        // Adjusts bottomAdd for a small document. The calculation above
        // assumes the document is at least twice the windowheight in size. If
        // it is less than that, then bottomAdd needs to be shrunk
        // proportional to the difference in size.
        if (documentHeight < windowHeight * 2) {
            const maxPixelsBelow = documentHeight - windowHeight;
            const t = 1 - pixelsBelow / Math.max(1, maxPixelsBelow);
            const clamp = Math.max(0, Math.min(1, t));
            adjustedBottomAdd *= clamp;
        }

        let scrollingDown = true;
        if (scrollTop < lastKnownScrollPosition) {
            scrollingDown = false;
        }

        if (scrollingDown) {
            // When scrolling down, move the threshold up towards the default
            // downwards threshold position. If near the bottom of the page,
            // adjustedBottomAdd will offset the threshold towards the bottom
            // of the page.
            const amountScrolledDown = scrollTop - lastKnownScrollPosition;
            const adjustedDefault = defaultDownThreshold + adjustedBottomAdd;
            threshold = Math.max(adjustedDefault, threshold - amountScrolledDown);
        } else {
            // When scrolling up, move the threshold down towards the default
            // upwards threshold position. If near the bottom of the page,
            // quickly transition the threshold back up where it normally
            // belongs.
            const amountScrolledUp = lastKnownScrollPosition - scrollTop;
            const adjustedDefault = defaultUpThreshold - pixelsAbove
                + Math.max(0, adjustedBottomAdd - defaultDownThreshold);
            threshold = Math.min(adjustedDefault, threshold + amountScrolledUp);
        }

        if (documentHeight <= windowHeight) {
            threshold = 0;
        }

        if (thresholdDebug) {
            const id = 'mdbook-threshold-debug-data';
            let data = document.getElementById(id);
            if (data === null) {
                data = document.createElement('div');
                data.id = id;
                data.style.cssText = `
                    position: fixed;
                    top: 50px;
                    right: 10px;
                    background-color: 0xeeeeee;
                    z-index: 9999;
                    pointer-events: none;
                `;
                document.body.appendChild(data);
            }
            data.innerHTML = `
                <table>
                  <tr><td>documentHeight</td><td>${documentHeight.toFixed(1)}</td></tr>
                  <tr><td>windowHeight</td><td>${windowHeight.toFixed(1)}</td></tr>
                  <tr><td>scrollTop</td><td>${scrollTop.toFixed(1)}</td></tr>
                  <tr><td>pixelsAbove</td><td>${pixelsAbove.toFixed(1)}</td></tr>
                  <tr><td>pixelsBelow</td><td>${pixelsBelow.toFixed(1)}</td></tr>
                  <tr><td>bottomAdd</td><td>${bottomAdd.toFixed(1)}</td></tr>
                  <tr><td>adjustedBottomAdd</td><td>${adjustedBottomAdd.toFixed(1)}</td></tr>
                  <tr><td>scrollingDown</td><td>${scrollingDown}</td></tr>
                  <tr><td>threshold</td><td>${threshold.toFixed(1)}</td></tr>
                </table>
            `;
            drawDebugLine();
        }

        lastKnownScrollPosition = scrollTop;
    }

    function drawDebugLine() {
        if (!document.body) {
            return;
        }
        const id = 'mdbook-threshold-debug-line';
        const existingLine = document.getElementById(id);
        if (existingLine) {
            existingLine.remove();
        }
        const line = document.createElement('div');
        line.id = id;
        line.style.cssText = `
            position: fixed;
            top: ${threshold}px;
            left: 0;
            width: 100vw;
            height: 2px;
            background-color: red;
            z-index: 9999;
            pointer-events: none;
        `;
        document.body.appendChild(line);
    }

    function mdbookEnableThresholdDebug() {
        thresholdDebug = true;
        updateThreshold();
        drawDebugLine();
    }

    window.mdbookEnableThresholdDebug = mdbookEnableThresholdDebug;

    // Updates which headers in the sidebar should be expanded. If the current
    // header is inside a collapsed group, then it, and all its parents should
    // be expanded.
    function updateHeaderExpanded(currentA) {
        // Add expanded to all header-item li ancestors.
        let current = currentA.parentElement;
        while (current) {
            if (current.tagName === 'LI' && current.classList.contains('header-item')) {
                current.classList.add('expanded');
            }
            current = current.parentElement;
        }
    }

    // Updates which header is marked as the "current" header in the sidebar.
    // This is done with a virtual Y threshold, where headers at or below
    // that line will be considered the current one.
    function updateCurrentHeader() {
        if (!headers || !headers.length) {
            return;
        }

        // Reset the classes, which will be rebuilt below.
        const els = document.getElementsByClassName('current-header');
        for (const el of els) {
            el.classList.remove('current-header');
        }
        for (const toggle of headerToggles) {
            toggle.classList.remove('expanded');
        }

        // Find the last header that is above the threshold.
        let lastHeader = null;
        for (const header of headers) {
            const rect = header.getBoundingClientRect();
            if (rect.top <= threshold) {
                lastHeader = header;
            } else {
                break;
            }
        }
        if (lastHeader === null) {
            lastHeader = headers[0];
            const rect = lastHeader.getBoundingClientRect();
            const windowHeight = window.innerHeight;
            if (rect.top >= windowHeight) {
                return;
            }
        }

        // Get the anchor in the summary.
        const href = '#' + lastHeader.id;
        const a = [...document.querySelectorAll('.header-in-summary')]
            .find(element => element.getAttribute('href') === href);
        if (!a) {
            return;
        }

        a.classList.add('current-header');

        updateHeaderExpanded(a);
    }

    // Updates which header is "current" based on the threshold line.
    function reloadCurrentHeader() {
        if (disableScroll) {
            return;
        }
        updateThreshold();
        updateCurrentHeader();
    }


    // When clicking on a header in the sidebar, this adjusts the threshold so
    // that it is located next to the header. This is so that header becomes
    // "current".
    function headerThresholdClick(event) {
        // See disableScroll description why this is done.
        disableScroll = true;
        setTimeout(() => {
            disableScroll = false;
        }, 100);
        // requestAnimationFrame is used to delay the update of the "current"
        // header until after the scroll is done, and the header is in the new
        // position.
        requestAnimationFrame(() => {
            requestAnimationFrame(() => {
                // Closest is needed because if it has child elements like <code>.
                const a = event.target.closest('a');
                const href = a.getAttribute('href');
                const targetId = href.substring(1);
                const targetElement = document.getElementById(targetId);
                if (targetElement) {
                    threshold = targetElement.getBoundingClientRect().bottom;
                    updateCurrentHeader();
                }
            });
        });
    }

    // Takes the nodes from the given head and copies them over to the
    // destination, along with some filtering.
    function filterHeader(source, dest) {
        const clone = source.cloneNode(true);
        clone.querySelectorAll('mark').forEach(mark => {
            mark.replaceWith(...mark.childNodes);
        });
        dest.append(...clone.childNodes);
    }

    // Scans page for headers and adds them to the sidebar.
    document.addEventListener('DOMContentLoaded', function() {
        const activeSection = document.querySelector('#mdbook-sidebar .active');
        if (activeSection === null) {
            return;
        }

        const main = document.getElementsByTagName('main')[0];
        headers = Array.from(main.querySelectorAll('h2, h3, h4, h5, h6'))
            .filter(h => h.id !== '' && h.children.length && h.children[0].tagName === 'A');

        if (headers.length === 0) {
            return;
        }

        // Build a tree of headers in the sidebar.

        const stack = [];

        const firstLevel = parseInt(headers[0].tagName.charAt(1));
        for (let i = 1; i < firstLevel; i++) {
            const ol = document.createElement('ol');
            ol.classList.add('section');
            if (stack.length > 0) {
                stack[stack.length - 1].ol.appendChild(ol);
            }
            stack.push({level: i + 1, ol: ol});
        }

        // The level where it will start folding deeply nested headers.
        const foldLevel = 3;

        for (let i = 0; i < headers.length; i++) {
            const header = headers[i];
            const level = parseInt(header.tagName.charAt(1));

            const currentLevel = stack[stack.length - 1].level;
            if (level > currentLevel) {
                // Begin nesting to this level.
                for (let nextLevel = currentLevel + 1; nextLevel <= level; nextLevel++) {
                    const ol = document.createElement('ol');
                    ol.classList.add('section');
                    const last = stack[stack.length - 1];
                    const lastChild = last.ol.lastChild;
                    // Handle the case where jumping more than one nesting
                    // level, which doesn't have a list item to place this new
                    // list inside of.
                    if (lastChild) {
                        lastChild.appendChild(ol);
                    } else {
                        last.ol.appendChild(ol);
                    }
                    stack.push({level: nextLevel, ol: ol});
                }
            } else if (level < currentLevel) {
                while (stack.length > 1 && stack[stack.length - 1].level > level) {
                    stack.pop();
                }
            }

            const li = document.createElement('li');
            li.classList.add('header-item');
            li.classList.add('expanded');
            if (level < foldLevel) {
                li.classList.add('expanded');
            }
            const span = document.createElement('span');
            span.classList.add('chapter-link-wrapper');
            const a = document.createElement('a');
            span.appendChild(a);
            a.href = '#' + header.id;
            a.classList.add('header-in-summary');
            filterHeader(header.children[0], a);
            a.addEventListener('click', headerThresholdClick);
            const nextHeader = headers[i + 1];
            if (nextHeader !== undefined) {
                const nextLevel = parseInt(nextHeader.tagName.charAt(1));
                if (nextLevel > level && level >= foldLevel) {
                    const toggle = document.createElement('a');
                    toggle.classList.add('chapter-fold-toggle');
                    toggle.classList.add('header-toggle');
                    toggle.addEventListener('click', () => {
                        li.classList.toggle('expanded');
                    });
                    const toggleDiv = document.createElement('div');
                    toggleDiv.textContent = '❱';
                    toggle.appendChild(toggleDiv);
                    span.appendChild(toggle);
                    headerToggles.push(li);
                }
            }
            li.appendChild(span);

            const currentParent = stack[stack.length - 1];
            currentParent.ol.appendChild(li);
        }

        const onThisPage = document.createElement('div');
        onThisPage.classList.add('on-this-page');
        onThisPage.append(stack[0].ol);
        const activeItemSpan = activeSection.parentElement;
        activeItemSpan.after(onThisPage);
    });

    document.addEventListener('DOMContentLoaded', reloadCurrentHeader);
    document.addEventListener('scroll', reloadCurrentHeader, { passive: true });
})();

