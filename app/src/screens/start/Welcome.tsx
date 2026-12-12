// Welcome: the first screen of a first visit. Three ways on: make an account, sign in, or go on without one.
import { B2 } from '../../ui';
import { BIG, Col, H1, Para, Start, Without } from './parts';

export default function Welcome() {
  return (
    <Start still={false} t0={6}>
      <Col gap={26}>
        <H1 s={76}>What would your bot really make?</H1>
        <Para w={430} s={18}>Test it on the real order book before you trade with it.</Para>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 10, width: 320, marginTop: 10 }}>
          <B2 kind="main" to="signup" h={54} style={BIG}>Create account</B2>
          <B2 to="signin" h={54} style={BIG}>Sign in</B2>
        </div>
        <Without />
      </Col>
    </Start>
  );
}
