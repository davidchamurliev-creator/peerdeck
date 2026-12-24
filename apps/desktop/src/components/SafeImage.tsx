import {
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode
} from "react";

interface SafeImageProps {
  src?: string | null;
  alt: string;
  className?: string;
  style?: CSSProperties;
  fallback?: ReactNode;
  onClick?: (event: React.MouseEvent<HTMLImageElement>) => void;
}

export function SafeImage({
  src,
  alt,
  className,
  style,
  fallback = null,
  onClick
}: SafeImageProps) {
  const imgRef = useRef<HTMLImageElement | null>(null);
  const [failed, setFailed] = useState(false);
  const [loaded, setLoaded] = useState(false);

  useLayoutEffect(() => {
    setFailed(false);
    const el = imgRef.current;
    if (src && el && el.complete && el.naturalWidth > 0) {
      setLoaded(true);
    } else {
      setLoaded(false);
    }
  }, [src]);

  if (!src || failed) {
    return <>{fallback}</>;
  }

  return (
    <span
      className={`ps-safe-img-shell ${className ?? ""}`.trim()}
      style={style}
    >
      {!loaded && <span className="ps-img-skeleton" aria-hidden="true" />}
      <img
        ref={imgRef}
        src={src}
        alt={alt}
        className={`ps-safe-img ${loaded ? "loaded" : ""}`.trim()}
        style={style?.objectFit ? { objectFit: style.objectFit } : undefined}
        onClick={onClick}
        onLoad={() => setLoaded(true)}
        onError={() => setFailed(true)}
      />
    </span>
  );
}
